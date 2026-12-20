//! Opens the approved screen, scrolls it by itself, and records every pause.

use crate::checks::PREVIEWS;
use crate::{fake, measure, ms, report::Report, Outcome};
use mf_core::grid::Grid;
use slint::{ComponentHandle, Image, LogicalSize, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

slint::include_modules!();

const EVENTS: usize = 3_000;
const OPENED: usize = 20_000;
const ROW: f64 = 153.0;
const ROWS_TOP: f64 = 533.0;
const BOTTOM: f32 = 118.0;
/// Previews held in memory. A full screen shows about 50.
const KEEP: usize = 100;
const COVER: usize = usize::MAX;

type Pixels = SharedPixelBuffer<Rgb8Pixel>;

/// Decodes previews on two worker threads. The newest requests go first; requests that have
/// scrolled away are dropped.
struct Previews {
    ready: HashMap<Key, (Image, u64)>,
    asked: HashMap<Key, ()>,
    queue: Arc<(Mutex<Vec<Key>>, Condvar)>,
    done: mpsc::Receiver<(Key, Option<Pixels>)>,
    tick: u64,
}

/// A preview and the size in screen pixels it is drawn at, so drawing never has to scale it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    id: usize,
    w: u32,
    h: u32,
}

/// Opens a preview and crops and shrinks it to exactly `w` by `h`.
fn load(file: &Path, w: u32, h: u32) -> Option<Pixels> {
    let img = image::open(file).ok()?.into_rgb8();
    let (iw, ih) = img.dimensions();
    // Crop to the shape of the tile first, keeping the middle, as "cover" would.
    let (cw, ch) = if iw as u64 * h as u64 > ih as u64 * w as u64 {
        ((ih as u64 * w as u64 / h as u64) as u32, ih)
    } else {
        (iw, (iw as u64 * h as u64 / w as u64) as u32)
    };
    let crop = image::imageops::crop_imm(&img, (iw - cw) / 2, (ih - ch) / 2, cw.max(1), ch.max(1)).to_image();
    let img = image::imageops::resize(&crop, w, h, image::imageops::FilterType::Triangle);
    Some(Pixels::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

impl Previews {
    fn new(data: PathBuf) -> Previews {
        let queue = Arc::new((Mutex::new(Vec::<Key>::new()), Condvar::new()));
        let (send, done) = mpsc::channel();
        for _ in 0..2 {
            let (queue, send, data) = (queue.clone(), send.clone(), data.clone());
            std::thread::spawn(move || {
              mf_core::background::lower_this_thread();
              loop {
                let key = {
                    let mut q = queue.0.lock().unwrap();
                    loop {
                        match q.pop() {
                            Some(id) => break id,
                            None => q = queue.1.wait(q).unwrap(),
                        }
                    }
                };
                let name = if key.id == COVER { "cover0.jpg".into() } else { format!("p{:04}.jpg", key.id) };
                if send.send((key, load(&data.join(name), key.w, key.h))).is_err() {
                    return;
                }
              }
            });
        }
        Previews { ready: HashMap::new(), asked: HashMap::new(), queue, done, tick: 0 }
    }

    /// The preview at this size in screen pixels if it is ready. Otherwise asks for it and
    /// returns an empty picture.
    fn get(&mut self, id: usize, w: f32, h: f32) -> Image {
        // Rounded to 8 pixels, so a window being resized does not ask for every size in between.
        let px = |v: f32| ((v / 8.0).round() as u32).clamp(1, 1000) * 8;
        let id = Key { id, w: px(w), h: px(h) };
        if let Some((img, used)) = self.ready.get_mut(&id) {
            *used = self.tick;
            return img.clone();
        }
        if self.asked.insert(id, ()).is_none() {
            let mut q = self.queue.0.lock().unwrap();
            q.push(id);
            if q.len() > 60 {
                let old = q.remove(0);
                self.asked.remove(&old);
            }
            self.queue.1.notify_one();
        }
        Image::default()
    }

    /// Takes in finished previews. Returns true if there were any.
    fn collect(&mut self) -> bool {
        self.tick += 1;
        let mut any = false;
        while let Ok((id, pixels)) = self.done.try_recv() {
            self.asked.remove(&id);
            if let Some(p) = pixels {
                self.ready.insert(id, (Image::from_rgb8(p), self.tick));
                any = true;
            }
        }
        while self.ready.len() > KEEP {
            let Some(old) = self.ready.iter().min_by_key(|(_, (_, used))| *used).map(|(id, _)| *id) else { break };
            self.ready.remove(&old);
        }
        any
    }
}

/// Changes only the entries that differ, and the length when needed.
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
    for (i, item) in new.into_iter().enumerate() {
        match model.row_data(i) {
            Some(old) if old == item => {}
            Some(_) => model.set_row_data(i, item),
            None => model.push(item),
        }
    }
}

struct Show {
    ui: Main,
    previews: Previews,
    rows: Rc<VecModel<EventRow>>,
    tiles: Rc<VecModel<PhotoTile>>,
    drawn: (bool, f64, u32, u32),
}

const TITLES: [&str; 6] = ["Field training exercise", "تخريج الضباط", "Vehicle inspection", "تمرين ميداني", "First aid course", "شهادة حضور دورة"];
const CLUES: [&str; 3] = ["Desert range, 8 vehicles, 24 people", "ساحة العرض، 15 شخصًا", "Main base, 12 vehicles"];

impl Show {
    fn size(&self) -> (f32, f32) {
        let w = self.ui.window();
        let s = w.size().to_logical(w.scale_factor());
        (s.width, s.height)
    }

    fn event(&mut self, i: usize, y: f64) -> EventRow {
        let (w, _) = self.size();
        let scale = self.ui.window().scale_factor();
        // The same sizes as in main.slint.
        let strip_x = if w < 820.0 { 16.0 } else { 332.0 };
        let tile_w = ((w - strip_x) / 6.0 - 3.0) * scale;
        let mut pic = |k: usize| self.previews.get((i * 5 + k) * 7 % PREVIEWS, tile_w, 112.0 * scale);
        EventRow {
            y: y as f32,
            title: TITLES[i % 6].into(),
            sub: format!("{} July {}, {} files", i % 28 + 1, 2026 - i / 160, 40 + i * 37 % 900).into(),
            clue: CLUES[i % 3].into(),
            more: format!("+{}", 35 + i * 37 % 900).into(),
            p0: pic(0), p1: pic(1), p2: pic(2), p3: pic(3), p4: pic(4),
        }
    }

    /// Puts everything that is visible at this scroll position on the screen.
    fn draw(&mut self, opened: bool, scroll: f64) {
        let arrived = self.previews.collect();
        let (w, h) = self.size();
        let now = (opened, scroll, w as u32, h as u32);
        if !arrived && now == self.drawn {
            return;
        }
        self.drawn = now;
        let view = (h - BOTTOM).max(0.0);
        self.ui.set_opened(opened);
        if opened {
            let scale = self.ui.window().scale_factor();
            let tiles = Grid::new(OPENED, w).visible(scroll, view);
            let tiles = tiles.iter().map(|t| PhotoTile {
                x: t.x, y: t.y, w: t.w, h: t.h,
                picture: self.previews.get(t.index * 11 % PREVIEWS, t.w * scale, t.h * scale),
            }).collect();
            update(&self.tiles, tiles);
        } else {
            self.ui.set_cover_y(-scroll.min(1000.0) as f32);
            if scroll < 446.0 {
                let scale = self.ui.window().scale_factor();
                let cover = self.previews.get(COVER, w * scale, 446.0 * scale);
                self.ui.set_cover(cover);
            }
            let first = (((scroll - ROWS_TOP) / ROW).floor().max(0.0) as usize).min(EVENTS);
            let last = (((scroll + view as f64 - ROWS_TOP) / ROW).ceil().max(0.0) as usize).min(EVENTS);
            let rows = (first..last).map(|i| self.event(i, ROWS_TOP + i as f64 * ROW - scroll)).collect();
            update(&self.rows, rows);
            self.ui.set_cursor((scroll / (EVENTS as f64 * ROW)) as f32);
        }
    }
}

#[derive(Default)]
struct Log {
    /// When each pause ended, and how long it lasted.
    pauses: Vec<(f64, Duration)>,
    ready: Option<Duration>,
    picture: Option<String>,
}

pub fn run(home: &Path, data: &Path, start: Instant, report: &mut Report) -> Outcome {
    let ui = Main::new()?;
    let (rows, tiles) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
    ui.set_rows(ModelRc::from(rows.clone()));
    ui.set_tiles(ModelRc::from(tiles.clone()));
    let mut r = fake::Rng::new(6);
    let months: Vec<f32> = (0..228).map(|i| 0.1 + r.below(100) as f32 / 400.0 + if i % 37 == 3 { 0.6 } else { 0.0 }).collect();
    ui.set_months(ModelRc::from(Rc::new(VecModel::from(months))));
    ui.set_mark(Image::load_from_path(&home.join("assets/brand/eagle.png")).unwrap_or_default());

    // Pictures drawn. Only some drawing methods report this.
    let frames = Rc::new(Cell::new(0usize));
    let counted = {
        let frames = frames.clone();
        ui.window().set_rendering_notifier(move |state, _| {
            if matches!(state, slint::RenderingState::AfterRendering) {
                frames.set(frames.get() + 1);
            }
        }).is_ok()
    };
    // Every method gets the first draw event and being covered or minimised from the window itself.
    let (drawn, hidden) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    {
        let (drawn, hidden) = (drawn.clone(), hidden.clone());
        ui.window().on_winit_window_event(move |_, event| {
            match event {
                WindowEvent::RedrawRequested => drawn.set(true),
                WindowEvent::Occluded(true) => hidden.set(true),
                _ => {}
            }
            EventResult::Propagate
        });
    }

    // Everything the real app keeps in memory, loaded behind the open window.
    let (peak, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let background = {
        let (peak, stop) = (peak.clone(), stop.clone());
        let file = data.join("faces.bin");
        std::thread::spawn(move || {
            // Read from disk behind the open window, at low priority, as the app will.
            mf_core::background::lower_this_thread();
            let faces = mf_core::faces::FaceIndex::load(&file).expect("faces.bin from prepare");
            let codes: Vec<u8> = (0..24_000_000u32).map(|i| i as u8).collect();
            let me = sysinfo::get_current_pid().expect("own process id");
            let mut system = sysinfo::System::new().expect("this computer's details");
            while !stop.load(Ordering::Relaxed) {
                system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[me]), false);
                if let Some(p) = system.process(me) {
                    peak.fetch_max(p.memory(), Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            std::hint::black_box((faces, codes));
        })
    };

    let log = Rc::new(RefCell::new(Log::default()));
    let mut show = Show { ui: ui.clone_strong(), previews: Previews::new(data.into()), rows, tiles, drawn: (false, -1.0, 0, 0) };
    ui.show()?;
    show.draw(false, 0.0);

    let photo = home.join("docs/results").join(format!(
        "screen-{}.png",
        std::env::var("MF_LABEL").unwrap_or(std::env::consts::OS.into())
    ));
    let timer = Timer::default();
    let (log2, frames2, drawn2, hidden2) = (log.clone(), frames.clone(), drawn.clone(), hidden.clone());
    let (mut last, mut last_draw, mut smooth_since) = (Instant::now(), Instant::now(), Instant::now());
    let mut first = None;
    let (mut scroll, mut opened, mut down, mut scan, mut jumps, mut phase) = (0.0f64, false, true, 0u64, 0u32, 0);
    let mut frames_at_start = 0;
    let fps = Rc::new(RefCell::new(0.0));
    let fps2 = fps.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(5), move || {
        let now = Instant::now();
        let mut log = log2.borrow_mut();
        // Ready means it has run smoothly for 0.2 s, so every delay while opening counts as opening.
        if first.is_none() {
            if now - last > Duration::from_millis(30) || !drawn2.get() {
                smooth_since = now;
            }
            last = now;
            show.draw(false, 0.0);
            if now - smooth_since < Duration::from_millis(200) && start.elapsed() < Duration::from_secs(20) {
                return;
            }
            log.ready = Some(smooth_since - start);
        }
        let began = *first.get_or_insert(now);
        let t = (now - began).as_secs_f64();
        // Only while measuring: the test closes its own window at the end.
        if t < 41.0 && show.ui.window().with_winit_window(|w| w.is_minimized() == Some(true) || w.is_visible() == Some(false)) == Some(true) {
            hidden2.set(true);
        }
        log.pauses.push((t, now - last));
        last = now;
        if t as u64 != scan {
            scan = t as u64;
            show.ui.set_scan(format!("Scanning {} of 310,000, 38 files per second", 120_400 + scan * 38).into());
        }
        if now - last_draw < Duration::from_millis(15) {
            return;
        }
        let step = (now - last_draw).as_secs_f64().min(0.1);
        last_draw = now;
        let (w, h) = show.size();
        let glide = |scroll: &mut f64, down: &mut bool, end: f64, fastest: f64| {
            let speed = 300.0 + fastest * (t * 0.9).sin().abs();
            *scroll += if *down { speed * step } else { -speed * step };
            if *scroll > end { *down = false }
            if *scroll < 0.0 { *down = true }
            *scroll = scroll.clamp(0.0, end.max(0.0));
        };
        match t {
            ..1.0 => {}
            ..16.0 => {
                if phase == 0 {
                    (phase, frames_at_start) = (1, frames2.get());
                }
                glide(&mut scroll, &mut down, ROWS_TOP + EVENTS as f64 * ROW - 600.0, 6_000.0)
            }
            ..31.0 => {
                if !opened {
                    (opened, scroll, down) = (true, 0.0, true);
                }
                glide(&mut scroll, &mut down, Grid::new(OPENED, w).height() - (h - BOTTOM) as f64, 8_000.0)
            }
            ..34.0 => {
                if phase == 1 {
                    phase = 2;
                    *fps2.borrow_mut() = (frames2.get() - frames_at_start) as f64 / 30.0;
                }
                let k = ((t - 31.0) / 3.0 * std::f64::consts::TAU).cos() as f32;
                show.ui.window().set_size(LogicalSize::new(990.0 + 290.0 * k, 800.0));
                glide(&mut scroll, &mut down, 1e5, 2_000.0)
            }
            ..38.0 => {
                let jump = ((t - 34.0) / 0.2) as u32 + 1;
                if jump != jumps {
                    jumps = jump;
                    show.ui.window().set_size(LogicalSize::new(1280.0, 800.0));
                    (opened, scroll) = (false, fake::Rng::new(jump as u64).below(400_000) as f64);
                }
            }
            ..41.0 => scroll = 200.0,
            _ => {
                if let Some(parent) = photo.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                log.picture = Some(match show.ui.window().take_snapshot() {
                    Ok(p) => match image::save_buffer(&photo, p.as_bytes(), p.width(), p.height(), image::ColorType::Rgba8) {
                        Ok(()) => photo.display().to_string(),
                        Err(e) => format!("could not be saved: {e}"),
                    },
                    Err(e) => format!("could not be taken: {e}"),
                });
                let _ = slint::quit_event_loop();
                return;
            }
        }
        show.draw(opened, scroll);
    });
    slint::run_event_loop()?;
    drop(timer);
    stop.store(true, Ordering::Relaxed);
    background.join().map_err(|_| "the background work failed")?;

    let log = log.borrow();
    let longest = |from: f64, to: f64| {
        log.pauses.iter().filter(|(t, _)| (from..to).contains(t)).map(|(_, d)| ms(*d)).fold(0.0, f64::max)
    };
    report.add(measure("Window ready", ms(log.ready.ok_or("the window never appeared")?), "ms", Some(2000.0)));
    report.add(measure("Longest pause just after opening", longest(0.0, 1.0), "ms", Some(50.0)));
    report.add(measure("Longest pause, scrolling event rows", longest(1.0, 16.0), "ms", Some(50.0)));
    report.add(measure("Longest pause, scrolling 20,000 photos", longest(16.0, 31.0), "ms", Some(50.0)));
    report.add(measure("Longest pause, changing window size", longest(31.0, 34.0), "ms", Some(50.0)));
    report.add(measure("Longest pause, jumping on the timeline", longest(34.0, 41.0), "ms", Some(50.0)));
    let over = log.pauses.iter().filter(|(t, d)| *t < 41.0 && ms(*d) > 50.0).count();
    report.add(measure("Pauses over 50 ms", over as f64, "in 41 s", None));
    if counted {
        report.add(measure("Pictures drawn while scrolling", *fps.borrow(), "per second", None));
    } else {
        report.fact("Pictures drawn", "this drawing method does not report it");
    }
    if hidden.get() || !drawn.get() || (counted && *fps.borrow() < 5.0) {
        report.problems.push("The window was hidden, minimised or hardly drawn, so the screen results do not count".into());
    }
    let mut worst: Vec<_> = log.pauses.iter().filter(|(t, _)| *t < 41.0).collect();
    worst.sort_by_key(|(_, d)| std::cmp::Reverse(*d));
    let worst: Vec<_> = worst.iter().take(6).map(|(t, d)| format!("{:.0} ms at {t:.1} s", ms(*d))).collect();
    report.fact("Worst pauses", worst.join(", "));
    report.add(measure("Most memory used", peak.load(Ordering::Relaxed) as f64 / 1e6, "MB", Some(300.0)));
    report.fact("Screen picture", log.picture.clone().unwrap_or("missing".into()));
    Ok(())
}
