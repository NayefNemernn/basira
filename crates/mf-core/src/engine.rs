//! Runs the AI models on this computer's processor. Nothing here goes online.

use ort::environment::Environment;
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const FACE_SIDE: usize = 112;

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
            detector: open(&env, &models.join("yunet.onnx"), threads)?,
            recogniser: open(&env, &models.join("sface.onnx"), threads)?,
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

    /// Turns a 112×112 face (blue, green, red planes, 0 to 255) into its fingerprint.
    pub fn embed(&mut self, bgr_112: &[f32]) -> Result<[f32; 128], EngineError> {
        let input = tensor(bgr_112, &[1, 3, FACE_SIDE, FACE_SIDE])?;
        let out = self.recogniser.run(ort::inputs![input]).map_err(run_error)?;
        let (_, values) = out[0].try_extract_tensor::<f32>().map_err(run_error)?;
        values
            .try_into()
            .map_err(|_| EngineError::Run(format!("fingerprint has {} numbers", values.len())))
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
