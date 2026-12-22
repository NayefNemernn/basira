//! Runs the AI models on this computer's processor. Nothing here goes online.

use image::{imageops::FilterType, Rgb, RgbImage};
use ort::environment::Environment;
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const FACE_SIDE: usize = 112;

/// The face finder and the matcher, in the AI folder.
pub const DETECTOR_FILE: &str = "yunet.onnx";
pub const MATCHER_FILE: &str = "edgeface.onnx";

/// Below this the detector is guessing.
const MIN_SCORE: f32 = 0.7;
/// Boxes sharing more than this much are the same face.
const SAME_FACE: f32 = 0.3;
/// Narrower faces, in pixels of the picture given, have too little detail to compare.
const MIN_WIDTH: f32 = 24.0;

/// A face in a picture. All positions are shares, 0 to 1, of the picture's width and height.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The two eyes, the nose tip and the two corners of the mouth, left in the picture first.
    pub points: [[f32; 2]; 5],
    pub score: f32,
}

/// How carefully to look for faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Look {
    /// At 640 pixels: quick, for a photo the user searches with.
    Once,
    /// Also at 1,024 pixels, which finds small faces in group photos.
    Twice,
}

#[derive(Debug)]
pub enum EngineError {
    LibraryMissing(PathBuf),
    ModelMissing(PathBuf),
    ModelDamaged(PathBuf),
    Run(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::LibraryMissing(p) => write!(f, "The AI library could not be loaded: {}", p.display()),
            Self::ModelMissing(p) => write!(f, "An AI file is missing: {}", p.display()),
            Self::ModelDamaged(p) => write!(f, "An AI file is damaged or unreadable: {}", p.display()),
            Self::Run(why) => write!(f, "The AI could not process this picture: {why}"),
        }
    }
}

impl std::error::Error for EngineError {}

fn run_error(e: ort::Error) -> EngineError {
    EngineError::Run(e.to_string())
}

/// ONNX Runtime can be started only once per program, so it is kept until the program ends.
static STARTED: Mutex<Option<Environment>> = Mutex::new(None);

fn start(runtime: &Path) -> Result<Environment, EngineError> {
    let missing = || EngineError::LibraryMissing(runtime.into());
    if !runtime.is_file() {
        return Err(missing());
    }
    let mut started = STARTED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(env) = &*started {
        return Ok(env.clone());
    }
    let env = ort::init_from(runtime)
        .map_err(|_| missing())?
        .with_telemetry(false)
        .build()
        .map_err(|_| missing())?;
    Ok(started.insert(env).clone())
}

pub struct Engine {
    env: Environment,
    detector: Session,
    recogniser: Session,
    threads: usize,
}

fn open(env: &Environment, file: &Path, threads: usize) -> Result<Session, EngineError> {
    if !file.is_file() {
        return Err(EngineError::ModelMissing(file.into()));
    }
    let build = || -> ort::Result<Session> {
        Session::builder(env)?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .with_intra_threads(threads)?
            // Waiting threads would otherwise keep a slow processor busy.
            .with_intra_op_spinning(false)?
            // Memory for one photo is given back before the next.
            .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])?
            .commit_from_file(file)
    };
    build().map_err(|_| EngineError::ModelDamaged(file.into()))
}

fn tensor(data: &[f32], shape: &[usize]) -> Result<Tensor<f32>, EngineError> {
    let want: usize = shape.iter().product();
    if data.len() != want {
        return Err(EngineError::Run(format!("expected {want} numbers, got {}", data.len())));
    }
    Tensor::from_array((shape.to_vec(), data.to_vec())).map_err(run_error)
}

impl Engine {
    /// `runtime` is the ONNX Runtime library file. `models` is the folder with the AI files.
    pub fn load(runtime: &Path, models: &Path, threads: usize) -> Result<Engine, EngineError> {
        let env = start(runtime)?;
        let threads = threads.max(1);
        Ok(Engine {
            detector: open(&env, &models.join(DETECTOR_FILE), threads)?,
            recogniser: open(&env, &models.join(MATCHER_FILE), threads)?,
            env,
            threads,
        })
    }

    /// Runs the face detector without reading its answer. Used to measure speed.
    pub fn detect_raw(&mut self, bgr: &[f32], w: usize, h: usize) -> Result<(), EngineError> {
        let input = tensor(bgr, &[1, 3, h, w])?;
        self.detector.run(ort::inputs![input]).map_err(run_error)?;
        Ok(())
    }

    /// Finds the faces in an upright picture, largest first.
    pub fn find_faces(&mut self, img: &RgbImage, look: Look) -> Result<Vec<Face>, EngineError> {
        let mut found = self.look_at(img, 640)?;
        if look == Look::Twice && img.width().max(img.height()) > 640 {
            found.extend(self.look_at(img, 1024)?);
        }
        if found.is_empty() {
            // A face that fills the picture is too large for the detector until it is shrunk.
            found = self.look_at(img, 320)?;
        }
        let mut faces = join_same(found);
        faces.retain(|f| f.w * img.width() as f32 >= MIN_WIDTH);
        faces.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
        Ok(faces)
    }

    fn look_at(&mut self, img: &RgbImage, side: usize) -> Result<Vec<Face>, EngineError> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Ok(Vec::new());
        }
        let scale = side as f32 / w.max(h) as f32;
        let to = |s: u32| ((s as f32 * scale).round() as u32).clamp(1, side as u32);
        let (nw, nh) = (to(w), to(h));
        let small = image::imageops::resize(img, nw, nh, FilterType::Triangle);
        // Blue, green and red planes, with black to the right and below.
        let mut input = vec![0f32; 3 * side * side];
        for (x, y, p) in small.enumerate_pixels() {
            for c in 0..3 {
                input[c * side * side + y as usize * side + x as usize] = p[2 - c] as f32;
            }
        }
        let out = self.detector.run(ort::inputs![tensor(&input, &[1, 3, side, side])?]).map_err(run_error)?;
        let read = |kind: &str| -> Result<Vec<Vec<f32>>, EngineError> {
            STRIDES
                .iter()
                .map(|s| {
                    let name = format!("{kind}_{s}");
                    let value = out.get(&name).ok_or_else(|| EngineError::Run(format!("no answer named {name}")))?;
                    Ok(value.try_extract_tensor::<f32>().map_err(run_error)?.1.to_vec())
                })
                .collect()
        };
        let mut faces = decode(&Outputs { cls: read("cls")?, obj: read("obj")?, bbox: read("bbox")?, kps: read("kps")? }, side, MIN_SCORE);
        // From pixels of the padded square to shares of the picture.
        for f in &mut faces {
            (f.x, f.y, f.w, f.h) = (f.x / nw as f32, f.y / nh as f32, f.w / nw as f32, f.h / nh as f32);
            f.points = f.points.map(|[x, y]| [x / nw as f32, y / nh as f32]);
        }
        Ok(faces)
    }

    /// The fingerprint of one face found in this picture.
    pub fn fingerprint(&mut self, img: &RgbImage, face: &Face) -> Result<[f32; 128], EngineError> {
        let upright = align(img, &face.points);
        // The matcher takes red first, unlike the detector.
        let planes: Vec<f32> = (0..3).flat_map(|c| upright.pixels().map(move |p| p[c] as f32)).collect();
        self.embed(&planes)
    }

    /// Turns a 112×112 face (red, green, blue planes, 0 to 255) into its fingerprint.
    pub fn embed(&mut self, rgb_112: &[f32]) -> Result<[f32; 128], EngineError> {
        let input = tensor(rgb_112, &[1, 3, FACE_SIDE, FACE_SIDE])?;
        let out = self.recogniser.run(ort::inputs![input]).map_err(run_error)?;
        let (_, values) = out[0].try_extract_tensor::<f32>().map_err(run_error)?;
        values
            .try_into()
            .map_err(|_| EngineError::Run(format!("fingerprint has {} numbers", values.len())))
    }

    /// Opens any other model on the same runtime, for comparing matchers.
    pub fn other_model(&self, file: &Path) -> Result<Model, EngineError> {
        Ok(Model { session: open(&self.env, file, self.threads)? })
    }

    /// Loads any other model and times one run on blank input, after one run to warm up.
    pub fn time_model(&mut self, file: &Path, shape: &[usize]) -> Result<Duration, EngineError> {
        let mut session = open(&self.env, file, self.threads)?;
        let blank = vec![0.0; shape.iter().product()];
        let mut took = Duration::ZERO;
        for _ in 0..2 {
            let input = tensor(&blank, shape)?;
            let start = Instant::now();
            session.run(ort::inputs![input]).map_err(run_error)?;
            took = start.elapsed();
        }
        Ok(took)
    }
}

/// A model opened with `Engine::other_model`.
pub struct Model {
    session: Session,
}

impl Model {
    /// Runs the model on one input of this shape and gives its first answer.
    pub fn run(&mut self, data: &[f32], shape: &[usize]) -> Result<Vec<f32>, EngineError> {
        let input = tensor(data, shape)?;
        let out = self.session.run(ort::inputs![input]).map_err(run_error)?;
        Ok(out[0].try_extract_tensor::<f32>().map_err(run_error)?.1.to_vec())
    }
}

/// The face turned and sized as matchers expect it: 112×112 pixels.
pub fn aligned(img: &RgbImage, face: &Face) -> RgbImage {
    align(img, &face.points)
}

/// The detector answers for squares of these sizes, in pixels.
const STRIDES: [usize; 3] = [8, 16, 32];

/// The detector's answers, one list per stride.
pub(crate) struct Outputs {
    cls: Vec<Vec<f32>>,
    obj: Vec<Vec<f32>>,
    bbox: Vec<Vec<f32>>,
    kps: Vec<Vec<f32>>,
}

/// Reads the detector's answers for a square input of `side` pixels, as OpenCV's
/// FaceDetectorYN does. Positions are in input pixels.
pub(crate) fn decode(out: &Outputs, side: usize, min_score: f32) -> Vec<Face> {
    let mut faces = Vec::new();
    for (i, stride) in STRIDES.iter().enumerate() {
        let (cols, s) = (side / stride, *stride as f32);
        for (cell, (cls, obj)) in out.cls[i].iter().zip(&out.obj[i]).enumerate() {
            let score = (cls.clamp(0.0, 1.0) * obj.clamp(0.0, 1.0)).sqrt();
            // Written this way round so that a score that is not a number is refused too.
            if !(score >= min_score) {
                continue;
            }
            let (Some(b), Some(k)) = (out.bbox[i].get(cell * 4..cell * 4 + 4), out.kps[i].get(cell * 10..cell * 10 + 10)) else {
                continue;
            };
            let (c, r) = ((cell % cols) as f32, (cell / cols) as f32);
            let (w, h) = (b[2].exp() * s, b[3].exp() * s);
            let face = Face {
                x: (c + b[0]) * s - w / 2.0,
                y: (r + b[1]) * s - h / 2.0,
                w,
                h,
                points: std::array::from_fn(|n| [(k[2 * n] + c) * s, (k[2 * n + 1] + r) * s]),
                score,
            };
            if [face.x, face.y, w, h].iter().chain(face.points.iter().flatten()).all(|v| v.is_finite()) {
                faces.push(face);
            }
        }
    }
    faces
}

/// The shared area of two boxes as a share of the area they cover together.
fn overlap(a: &Face, b: &Face) -> f32 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / (a.w * a.h + b.w * b.h - w * h)
}

/// Keeps the best of the boxes that lie on the same face.
fn join_same(mut found: Vec<Face>) -> Vec<Face> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::new();
    for f in found {
        if kept.iter().all(|k| overlap(k, &f) <= SAME_FACE) {
            kept.push(f);
        }
    }
    kept
}

/// Where the matcher expects the five points in its 112×112 picture.
const REFERENCE: [[f32; 2]; 5] =
    [[38.2946, 51.6963], [73.5318, 51.5014], [56.0252, 71.7366], [41.5493, 92.3655], [70.7299, 92.2041]];

/// Turns, sizes and moves the face so that its points lie where the matcher expects them.
pub(crate) fn align(img: &RgbImage, points: &[[f32; 2]; 5]) -> RgbImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let src = points.map(|[x, y]| [x * w, y * h]);
    let mean = |p: &[[f32; 2]; 5]| [0, 1].map(|i| p.iter().map(|q| q[i]).sum::<f32>() / 5.0);
    let (sm, dm) = (mean(&src), mean(&REFERENCE));
    // The closest turn and size, by least squares, from the matcher's picture back to the photo.
    let (mut same, mut cross, mut len) = (0.0, 0.0, 0.0);
    for (s, d) in src.iter().zip(&REFERENCE) {
        let (sx, sy, dx, dy) = (s[0] - sm[0], s[1] - sm[1], d[0] - dm[0], d[1] - dm[1]);
        same += sx * dx + sy * dy;
        cross += sx * dy - sy * dx;
        len += sx * sx + sy * sy;
    }
    let mut out = RgbImage::new(FACE_SIDE as u32, FACE_SIDE as u32);
    let size = (same * same + cross * cross).sqrt();
    if !(size > 1e-6) || !(len > 1e-6) {
        return out;
    }
    // Inverse of the turn-and-size (a, b) = (same, cross) / len.
    let back = len / (size * size);
    let (a, b) = (same * back, cross * back);
    // A face much larger than 112 pixels is averaged from several places per pixel.
    let n = (len / size).ceil().clamp(1.0, 6.0) as u32;
    for (x, y, p) in out.enumerate_pixels_mut() {
        let mut sum = [0f32; 3];
        for i in 0..n * n {
            let part = |k: u32| (k as f32 + 0.5) / n as f32 - 0.5;
            let (dx, dy) = (x as f32 + part(i % n) - dm[0], y as f32 + part(i / n) - dm[1]);
            let at = sample(img, sm[0] + a * dx + b * dy, sm[1] - b * dx + a * dy);
            (0..3).for_each(|c| sum[c] += at[c]);
        }
        *p = Rgb(sum.map(|v| (v / (n * n) as f32).round() as u8));
    }
    out
}

/// The colour between pixels. Outside the picture it is black.
fn sample(img: &RgbImage, x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let get = |x: f32, y: f32| {
        if x < 0.0 || y < 0.0 || x >= img.width() as f32 || y >= img.height() as f32 {
            return [0.0; 3];
        }
        img.get_pixel(x as u32, y as u32).0.map(f32::from)
    };
    let (p, q, r, s) = (get(x0, y0), get(x0 + 1.0, y0), get(x0, y0 + 1.0), get(x0 + 1.0, y0 + 1.0));
    std::array::from_fn(|c| (p[c] * (1.0 - fx) + q[c] * fx) * (1.0 - fy) + (r[c] * (1.0 - fx) + s[c] * fx) * fy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(x: f32, score: f32) -> Face {
        Face { x, y: 0.0, w: 0.2, h: 0.2, points: [[0.0; 2]; 5], score }
    }

    #[test]
    fn align_puts_eyes_in_place() {
        // The reference points turned by 25 degrees, 3 times larger, moved to (200, 150).
        let (sin, cos) = 25f32.to_radians().sin_cos();
        let mut img = RgbImage::new(640, 480);
        let points = REFERENCE.map(|[x, y]| {
            let (x, y) = (x - 56.0, y - 56.0);
            [200.0 + 3.0 * (cos * x - sin * y), 150.0 + 3.0 * (sin * x + cos * y)]
        });
        for p in &points {
            for (dx, dy) in (-6..=6).flat_map(|a| (-6..=6).map(move |b| (a, b))) {
                img.put_pixel((p[0].round() as i32 + dx) as u32, (p[1].round() as i32 + dy) as u32, Rgb([255; 3]));
            }
        }
        let out = align(&img, &points.map(|[x, y]| [x / 640.0, y / 480.0]));
        for [rx, ry] in REFERENCE {
            // The middle of the light around the reference point.
            let (mut sx, mut sy, mut all) = (0.0, 0.0, 0.0);
            for (x, y, p) in out.enumerate_pixels() {
                if (x as f32 - rx).abs() < 7.0 && (y as f32 - ry).abs() < 7.0 {
                    (sx, sy, all) = (sx + x as f32 * p[0] as f32, sy + y as f32 * p[0] as f32, all + p[0] as f32);
                }
            }
            assert!(all > 0.0 && (sx / all - rx).abs() < 1.0 && (sy / all - ry).abs() < 1.0, "{rx},{ry}");
        }
        // Points all in one place cannot be aligned, but must not break anything.
        align(&img, &[[0.5; 2]; 5]);
    }

    #[test]
    fn overlapping_boxes_become_one() {
        assert!((overlap(&boxed(0.0, 1.0), &boxed(0.1, 1.0)) - 1.0 / 3.0).abs() < 1e-5);
        assert_eq!(overlap(&boxed(0.0, 1.0), &boxed(0.5, 1.0)), 0.0);
        let kept = join_same(vec![boxed(0.0, 0.8), boxed(0.02, 0.9), boxed(0.5, 0.75)]);
        assert_eq!(kept.iter().map(|f| f.score).collect::<Vec<_>>(), [0.9, 0.75]);
    }

    #[test]
    fn answers_are_read_as_opencv_does() {
        let cells = |s: usize| (64 / s) * (64 / s);
        let blank = |n: usize| STRIDES.iter().map(|s| vec![0.0; cells(*s) * n]).collect::<Vec<_>>();
        let mut out = Outputs { cls: blank(1), obj: blank(1), bbox: blank(4), kps: blank(10) };
        // Stride 16 on a 64-pixel input: 4 cells a row, so cell 6 is column 2, row 1.
        (out.cls[1][6], out.obj[1][6]) = (1.5, 0.64);
        out.bbox[1][24..28].copy_from_slice(&[0.5, 0.25, 2f32.ln(), 0.0]);
        out.kps[1][60..62].copy_from_slice(&[0.5, 1.0]);
        out.cls[0][0] = f32::NAN;
        let f = decode(&out, 64, 0.7);
        assert_eq!(f.len(), 1);
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} not {b}");
        (near(f[0].score, 0.8), near(f[0].x, 24.0), near(f[0].y, 12.0), near(f[0].w, 32.0), near(f[0].h, 16.0));
        (near(f[0].points[0][0], 40.0), near(f[0].points[0][1], 32.0));
    }
}
