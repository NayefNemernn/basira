//! The Send panel. The send desk counts and copies; this only shows its answers and passes on
//! what the user chose. Nothing here touches a file, the library or the network.

use crate::library_view::{count_text, plural, size_text};
use crate::App;
use mf_app::send_desk::{SendAnswer, SendAsk, SendDesk, Summary};
use mf_core::chosen::What;
use mf_core::copies::CopyDone;
use slint::{ModelRc, SharedString, VecModel};
use std::path::PathBuf;

pub struct SendPage {
    desk: SendDesk,
    what: Option<What>,
    /// The question whose answer fills the panel.
    asked: u64,
    summary: Option<Summary>,
    /// The copy running or finished, and its folder.
    copying: u64,
    done: Option<CopyDone>,
}

fn lines(v: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

/// "Send 48 files (212 MB)"
pub fn title(s: &Summary) -> String {
    match s.files {
        0 => "Send".into(),
        n => format!("Send {} ({})", plural(n as u64, "file", "files"), size_text(s.bytes)),
    }
}

/// One line for each count that is not zero.
pub fn summary_lines(s: &Summary, clean: bool) -> Vec<String> {
    let mut out = Vec::new();
    if s.away > 0 {
        out.push(format!("{} on a drive that is not connected: left out.", plural(s.away as u64, "file is", "files are")));
    }
    if s.cloud > 0 {
        out.push(format!("{} only in the cloud: left out.", plural(s.cloud as u64, "file is", "files are")));
    }
    if clean && s.as_they_are > 0 {
        let n = s.as_they_are as u64;
        out.push(if n == 1 {
            "1 file is not a photo: it goes as it is, with any details inside it.".to_string()
        } else {
            format!("{} files are not photos: they go as they are, with any details inside them.", count_text(n))
        });
    }
    if clean && s.cannot_clean > 0 {
        out.push(format!(
            "{} cannot have the place details removed yet, such as HEIC: left out. Turn off removing details to include them.",
            plural(s.cannot_clean as u64, "photo", "photos")
        ));
    }
    out
}

/// What the panel says when a copy has ended.
pub fn copy_lines(d: &CopyDone) -> (String, Vec<String>) {
    let name = d.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let head = if d.stopped {
        format!("Stopped. {} copied to {name}.", plural(d.copied as u64, "file", "files"))
    } else {
        format!("{} copied to {name}.", plural(d.copied as u64, "file", "files"))
    };
    let mut more = Vec::new();
    if d.failed > 0 {
        more.push(format!("{} could not be read or changed while copying, and were not copied.", plural(d.failed as u64, "file", "files")));
    }
    if d.left_out > 0 {
        more.push(format!("{} left out: their place details could not be removed.", plural(d.left_out as u64, "photo", "photos")));
    }
    (head, more)
}

impl SendPage {
    pub fn new(desk: SendDesk) -> SendPage {
        SendPage { desk, what: None, asked: 0, summary: None, copying: 0, done: None }
    }

    /// Opens the panel for `what` at once; the counts follow.
    pub fn open(&mut self, ui: &App, what: What) {
        self.asked = self.desk.ask(SendAsk::Look(what.clone()));
        self.what = Some(what);
        self.summary = None;
        self.done = None;
        self.copying = 0;
        ui.set_send_title("Send".into());
        ui.set_send_state("look".into());
        ui.set_send_counting(true);
        ui.set_send_can_send(false);
        ui.set_send_lines(lines(Vec::new()));
        ui.set_send_folder_offer("".into());
        ui.set_panel("send".into());
    }

    /// The event's whole folder instead.
    pub fn whole_folder(&mut self, ui: &App) {
        if let Some(offer) = self.summary.as_ref().and_then(|s| s.folder.clone()) {
            self.open(ui, offer.what);
        }
    }

    /// The user chose where the new folder goes.
    pub fn copy_into(&mut self, ui: &App, inside: PathBuf) {
        let Some(what) = self.what.clone() else { return };
        self.copying = self.desk.ask(SendAsk::Folder { what, inside, clean: ui.get_send_clean() });
        ui.set_send_state("copying".into());
        ui.set_send_progress("Copying…".into());
    }

    pub fn stop(&mut self) {
        self.desk.ask(SendAsk::Stop);
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.done.as_ref().map(|d| d.folder.clone())
    }

    /// The details choice changed: the lines say other things.
    pub fn changed(&mut self, ui: &App) {
        if let Some(s) = &self.summary {
            ui.set_send_lines(lines(summary_lines(s, ui.get_send_clean())));
        }
    }

    /// The panel was closed. A copy goes on until it ends or is stopped.
    pub fn closed(&mut self) {}

    /// Takes in the desk's answers. Called often.
    pub fn tick(&mut self, ui: &App) {
        for (n, answer) in self.desk.answers() {
            match answer {
                SendAnswer::Ready(s) if n == self.asked => {
                    crate::measure::answered("Send panel");
                    ui.set_send_counting(false);
                    ui.set_send_title(title(&s).into());
                    ui.set_send_can_send(s.files > 0);
                    ui.set_send_lines(lines(summary_lines(&s, ui.get_send_clean())));
                    ui.set_send_folder_offer(
                        s.folder.as_ref().map_or(String::new(), |f| format!("Whole folder: {} ({})", f.title, plural(f.files as u64, "file", "files"))).into(),
                    );
                    self.summary = Some(s);
                }
                SendAnswer::Copying { done, all } if n == self.copying => {
                    ui.set_send_progress(format!("Copying {} of {}", count_text(done as u64), count_text(all as u64)).into());
                }
                SendAnswer::Copied(d) if n == self.copying => {
                    let (head, more) = copy_lines(&d);
                    ui.set_send_state("copied".into());
                    ui.set_send_result(head.into());
                    ui.set_send_result_lines(lines(more));
                    self.done = Some(d);
                }
                SendAnswer::Failed(why) if n == self.asked || n == self.copying => {
                    ui.set_send_counting(false);
                    ui.set_send_state("failed".into());
                    ui.set_send_result(why.into());
                    ui.set_send_result_lines(lines(Vec::new()));
                }
                _ => {}
            }
        }
    }
}
