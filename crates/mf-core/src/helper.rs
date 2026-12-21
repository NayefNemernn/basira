//! A second process that opens pictures and runs the face AI, so a damaged photo can only stop
//! the helper, never the app. It is given file paths and answers with previews and faces. It
//! never gets the password and never opens the library.

use crate::background::lower_this_thread;
use crate::engine::{Engine, Face, Look};
use crate::picture::open_upright;
use crate::previews::{make_cover, make_small, PreviewError};
use image::{ImageError, RgbImage};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::Duration;

/// Longer messages than this are a mistake, not a picture.
const LONGEST: usize = 64 * 1024 * 1024;

/// Where the AI's files are.
#[derive(Clone, Debug, PartialEq)]
pub struct AiFiles {
    /// The ONNX Runtime library.
    pub runtime: PathBuf,
    /// The folder with the models.
    pub models: PathBuf,
}

/// What to make from one photo.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ask {
    pub path: PathBuf,
    pub small: bool,
    pub cover: bool,
    pub faces: Option<Look>,
    /// A face's place (x, y, width, height as shares of the picture) to cut a portrait around.
    pub portrait: Option<[f32; 4]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FoundFace {
    pub face: Face,
    #[serde(with = "print_bytes")]
    pub print: [i8; 128],
}

/// serde has no arrays this long, so the fingerprint travels as a list.
mod print_bytes {
    use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &[i8; 128], s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<[i8; 128], D::Error> {
        Vec::<i8>::deserialize(d)?.try_into().map_err(|_| D::Error::custom("wrong fingerprint length"))
    }
}

/// Why something was not made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fault {
    /// A kind of picture the app cannot open yet.
    Unsupported,
    Damaged,
    /// The file is no longer there.
    Gone,
    AiMissing(String),
    /// The photo stopped the helper.
    Crashed,
    TooSlow,
    /// The helper could not be started, so the photo was not even tried.
    NoHelper(String),
}

/// What was made, one entry for each thing asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Answer {
    pub small: Option<Result<Vec<u8>, Fault>>,
    pub cover: Option<Result<Vec<u8>, Fault>>,
    pub faces: Option<Result<Vec<FoundFace>, Fault>>,
    pub portrait: Option<Result<Vec<u8>, Fault>>,
}

impl Answer {
    /// The same fault for everything asked for.
    fn all(ask: &Ask, fault: Fault) -> Answer {
        Answer {
            small: ask.small.then(|| Err(fault.clone())),
            cover: ask.cover.then(|| Err(fault.clone())),
            faces: ask.faces.map(|_| Err(fault.clone())),
            portrait: ask.portrait.map(|_| Err(fault)),
        }
    }
}

fn wrong(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

fn send(out: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let bytes = postcard::to_stdvec(message).map_err(wrong)?;
    if bytes.len() > LONGEST {
        return Err(wrong("message too long"));
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()
}

/// The next message, or `None` when the other side has closed.
fn receive<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<T>> {
    let mut len = [0; 4];
    match input.read_exact(&mut len) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        r => r?,
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > LONGEST {
        return Err(wrong("message too long"));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    postcard::from_bytes(&bytes).map(Some).map_err(wrong)
}

// ---- The helper's side ----

pub(crate) fn preview_fault(e: PreviewError) -> Fault {
    match e {
        PreviewError::Unsupported => Fault::Unsupported,
        PreviewError::Damaged(_) => Fault::Damaged,
        PreviewError::Gone => Fault::Gone,
    }
}

fn open(path: &Path, min_short_side: u16) -> Result<RgbImage, Fault> {
    open_upright(path, min_short_side).map_err(|e| match e {
        ImageError::Unsupported(_) => Fault::Unsupported,
        ImageError::IoError(e) if e.kind() == io::ErrorKind::NotFound => Fault::Gone,
        _ => Fault::Damaged,
    })
}

fn find(engine: &mut Engine, path: &Path, look: Look) -> Result<Vec<FoundFace>, Fault> {
    let img = open(path, if look == Look::Once { 640 } else { 1024 })?;
    let faces = engine.find_faces(&img, look).map_err(|_| Fault::Damaged)?;
    let mut found = Vec::with_capacity(faces.len());
    for face in faces {
        let print = engine.fingerprint(&img, &face).map_err(|_| Fault::Damaged)?;
        // An empty fingerprint can match nothing, so the face is left out.
        if let Some(print) = crate::faces::pack(&print) {
            found.push(FoundFace { face, print });
        }
    }
    Ok(found)
}

/// Portraits are this many pixels wide and high.
const PORTRAIT: (u32, u32) = (360, 480);

/// A 3:4 picture around a face, which takes up 45% of its height.
fn portrait(path: &Path, [x, y, w, h]: [f32; 4]) -> Result<Vec<u8>, Fault> {
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return Err(Fault::Damaged);
    }
    // Opened just large enough for the face to be sharp.
    let img = open(path, (216.0 / h).clamp(480.0, 6000.0) as u16)?;
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let fit = (ih / PORTRAIT.1 as f32).min(iw / PORTRAIT.0 as f32);
    let scale = (h * ih / 0.45 / PORTRAIT.1 as f32).min(fit);
    let (cw, ch) = (PORTRAIT.0 as f32 * scale, PORTRAIT.1 as f32 * scale);
    let left = ((x + w / 2.0) * iw - cw / 2.0).clamp(0.0, (iw - cw).max(0.0));
    let top = ((y + h / 2.0) * ih - ch / 2.0).clamp(0.0, (ih - ch).max(0.0));
    let cut = image::imageops::crop_imm(&img, left as u32, top as u32, (cw as u32).max(1), (ch as u32).max(1)).to_image();
    let cut = image::imageops::resize(&cut, PORTRAIT.0, PORTRAIT.1, image::imageops::FilterType::Triangle);
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&cut).map_err(|_| Fault::Damaged)?;
    Ok(out)
}

/// Answers questions until the other side closes.
pub fn serve(ai: &AiFiles, low_priority: bool, input: impl Read, output: impl Write) -> io::Result<()> {
    serve_watched(ai, low_priority, input, output, &|_| {})
}

/// As `serve`, calling `before` ahead of each question. Tests use it to crash or hang on purpose.
pub fn serve_watched(ai: &AiFiles, low_priority: bool, mut input: impl Read, mut output: impl Write, before: &dyn Fn(&Ask)) -> io::Result<()> {
    let threads = if low_priority {
        lower_this_thread();
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(2)
    };
    // Loaded with the first question that needs it, and only once.
    let mut engine: Option<Result<Engine, String>> = None;
    while let Some(ask) = receive::<Ask>(&mut input)? {
        before(&ask);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Answer {
            small: ask.small.then(|| make_small(&ask.path).map_err(preview_fault)),
            cover: ask.cover.then(|| make_cover(&ask.path).map_err(preview_fault)),
            faces: ask.faces.map(|look| {
                match engine.get_or_insert_with(|| Engine::load(&ai.runtime, &ai.models, threads).map_err(|e| e.to_string())) {
                    Ok(engine) => find(engine, &ask.path, look),
                    Err(why) => Err(Fault::AiMissing(why.clone())),
                }
            }),
            portrait: ask.portrait.map(|place| portrait(&ask.path, place)),
        }));
        send(&mut output, &caught.unwrap_or_else(|_| Answer::all(&ask, Fault::Damaged)))?;
    }
    Ok(())
}

/// The first argument of a program that should act as the helper.
pub const FLAG: &str = "--helper";

/// Acts as the helper if the program was started as one. Returns the exit code when it is done,
/// or `None` if this is an ordinary start.
pub fn run_if_asked(args: &[OsString], before: &dyn Fn(&Ask)) -> Option<i32> {
    if args.first()? != FLAG {
        return None;
    }
    // Never an ordinary start with a window, whatever else is missing.
    let [_, runtime, models, priority, ..] = args else { return Some(2) };
    let ai = AiFiles { runtime: runtime.into(), models: models.into() };
    // A crash is reported to the app by the helper ending; nothing is written about the photo.
    std::panic::set_hook(Box::new(|_| {}));
    Some(match serve_watched(&ai, priority == "low", io::stdin().lock(), io::stdout().lock(), before) {
        Ok(()) => 0,
        Err(_) => 1,
    })
}

// ---- The app's side ----

/// How to start the helper: normally the app's own program with special arguments.
#[derive(Clone, Debug)]
pub struct HelperCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl HelperCommand {
    pub fn new(program: PathBuf, ai: &AiFiles, low_priority: bool) -> HelperCommand {
        let priority = if low_priority { "low" } else { "normal" };
        HelperCommand { program, args: vec![FLAG.into(), ai.runtime.clone().into(), ai.models.clone().into(), priority.into()] }
    }
}

struct Running {
    child: Child,
    input: ChildStdin,
    answers: Receiver<Answer>,
}

/// The helper processes running right now, to count their memory with the app's.
static IDS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

pub fn helper_ids() -> Vec<u32> {
    IDS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

impl Drop for Running {
    /// The helper only reads, so it can be ended at any moment.
    fn drop(&mut self) {
        let id = self.child.id();
        IDS.lock().unwrap_or_else(|e| e.into_inner()).retain(|i| *i != id);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One helper process, started when first asked and started again if a photo stops it.
pub struct Helper {
    command: HelperCommand,
    limit: Duration,
    running: Option<Running>,
}

impl Helper {
    /// `limit` is the longest one photo may take.
    pub fn new(command: HelperCommand, limit: Duration) -> Helper {
        Helper { command, limit, running: None }
    }

    /// Asks for one photo. Every problem is a `Fault` inside the answer.
    pub fn ask(&mut self, ask: &Ask) -> Answer {
        match self.once(ask) {
            Ok(answer) => answer,
            // The AI may be what stopped it: the previews get a try of their own.
            Err(fault) if !matches!(fault, Fault::NoHelper(_)) && ask.faces.is_some() && (ask.small || ask.cover) => {
                let rest = Ask { faces: None, ..ask.clone() };
                let mut answer = self.once(&rest).unwrap_or_else(|f| Answer::all(&rest, f));
                answer.faces = Some(Err(fault));
                answer
            }
            Err(fault) => Answer::all(ask, fault),
        }
    }

    fn once(&mut self, ask: &Ask) -> Result<Answer, Fault> {
        // One that ended by itself since the last photo is not this photo's fault.
        if self.running.as_mut().is_some_and(|r| !matches!(r.child.try_wait(), Ok(None))) {
            self.running = None;
        }
        let running = match &mut self.running {
            Some(r) => r,
            none => none.insert(start(&self.command).map_err(|e| Fault::NoHelper(e.to_string()))?),
        };
        let answer = match send(&mut running.input, ask) {
            // A path that is not text cannot be sent, and cannot be in the library either.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => return Err(Fault::Damaged),
            Err(_) => Err(Fault::Crashed),
            Ok(()) => running.answers.recv_timeout(self.limit).map_err(|e| match e {
                RecvTimeoutError::Timeout => Fault::TooSlow,
                RecvTimeoutError::Disconnected => Fault::Crashed,
            }),
        };
        if answer.is_err() {
            self.running = None;
        }
        answer
    }

    /// The running helper's process, for measuring its memory.
    pub fn process_id(&self) -> Option<u32> {
        self.running.as_ref().map(|r| r.child.id())
    }

    /// Ends the process. The next question starts a new one.
    pub fn close(&mut self) {
        self.running = None;
    }
}

fn start(command: &HelperCommand) -> io::Result<Running> {
    let mut c = Command::new(&command.program);
    c.args(&command.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // A Mac otherwise keeps about 150 MB of freed memory in each helper.
    #[cfg(target_os = "macos")]
    c.env("MallocLargeCache", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = c.spawn()?;
    let (Some(input), Some(mut output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("no pipes"));
    };
    let (found, answers) = channel();
    // Ends when the helper does, because its output then closes.
    std::thread::Builder::new().name("helper answers".into()).spawn(move || {
        while let Ok(Some(answer)) = receive::<Answer>(&mut output) {
            if found.send(answer).is_err() {
                break;
            }
        }
    })?;
    IDS.lock().unwrap_or_else(|e| e.into_inner()).push(child.id());
    Ok(Running { child, input, answers })
}
