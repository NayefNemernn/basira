//! Timing for the speed checks, only with MF_MEASURE=1: pauses on the display thread,
//! opening, search and memory. Plan 1's pause log, moved into the app.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Log {
    start: Option<Instant>,
    /// (seconds since start, gap in ms) for every 5 ms beat.
    pauses: Vec<(f64, f64)>,
    unlock: Option<f64>,
    opened: Option<f64>,
    asked: Option<(String, f64)>,
    answers: Vec<(String, f64)>,
    spans: Vec<(String, f64, f64)>,
    span_start: Option<(String, f64)>,
    peak: Arc<AtomicU64>,
}

thread_local! {
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
    static BEAT: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

pub fn on() -> bool {
    std::env::var("MF_MEASURE").is_ok_and(|v| v == "1")
}

fn now() -> f64 {
    LOG.with(|l| l.borrow().as_ref().and_then(|l| l.start).map_or(0.0, |s| s.elapsed().as_secs_f64()))
}

fn with(f: impl FnOnce(&mut Log, f64)) {
    let t = now();
    LOG.with(|l| {
        if let Some(l) = l.borrow_mut().as_mut() {
            f(l, t)
        }
    });
}

/// Starts the 5 ms beat and the memory watcher.
pub fn start() {
    if !on() {
        return;
    }
    let peak = Arc::new(AtomicU64::new(0));
    LOG.with(|l| *l.borrow_mut() = Some(Log { start: Some(Instant::now()), peak: peak.clone(), ..Log::default() }));
    std::thread::spawn(move || {
        let Ok(me) = sysinfo::get_current_pid() else { return };
        let Ok(mut system) = sysinfo::System::new() else { return };
        loop {
            // Files that several processes share are counted in each, so this is a little too high.
            let mut all = vec![me];
            all.extend(mf_core::helper::helper_ids().into_iter().map(sysinfo::Pid::from_u32));
            system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&all), true);
            let memory = all.iter().filter_map(|id| system.process(*id)).map(|p| p.memory()).sum();
            peak.fetch_max(memory, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let mut last = Instant::now();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(5), move || {
        let n = Instant::now();
        let gap = (n - last).as_secs_f64() * 1000.0;
        last = n;
        with(|l, t| l.pauses.push((t, gap)));
    });
    BEAT.with(|b| *b.borrow_mut() = Some(timer));
}

pub fn unlock_pressed() {
    with(|l, t| l.unlock = Some(t));
}
pub fn library_shown() {
    with(|l, t| l.opened = l.opened.or(Some(t)));
}
/// The user asked for something: the next `answered` with the same name ends the clock.
pub fn asked(what: &str) {
    with(|l, t| l.asked = Some((what.into(), t)));
}
pub fn answered(what: &str) {
    with(|l, t| {
        if let Some((name, from)) = l.asked.take_if(|(name, _)| name == what) {
            l.answers.push((name, (t - from) * 1000.0));
        }
    });
}
pub fn begin(name: &str) {
    with(|l, t| l.span_start = Some((name.to_string(), t)));
}
pub fn end() {
    with(|l, t| {
        if let Some((name, from)) = l.span_start.take() {
            l.spans.push((name, from, t));
        }
    });
}

/// The results as Markdown table rows.
pub fn report() -> String {
    let mut out = String::from("| Check | Result | Limit |\n|---|---|---|\n");
    LOG.with(|l| {
        let Some(l) = l.borrow().as_ref().map(|l| {
            let longest = |from: f64, to: f64| {
                l.pauses.iter().filter(|(t, _)| (from..to).contains(t)).map(|p| p.1).fold(0.0, f64::max)
            };
            let over = |from: f64, to: f64| l.pauses.iter().filter(|(t, g)| (from..to).contains(t) && *g > 50.0).count();
            let mut rows = Vec::new();
            if let (Some(u), Some(o)) = (l.unlock, l.opened) {
                rows.push(format!("| Opening the library after the password | {:.0} ms | 2000 ms |", (o - u) * 1000.0));
                rows.push(format!("| Longest pause in the first second after opening | {:.0} ms | 50 ms |", longest(o, o + 1.0)));
            }
            for (name, from, to) in &l.spans {
                rows.push(format!("| Longest pause, {name} | {:.0} ms | 50 ms |", longest(*from, *to)));
                rows.push(format!("| Pauses over 50 ms, {name} | {} in {:.0} s | |", over(*from, *to), to - from));
            }
            for (name, took) in &l.answers {
                // 150 ms of a name search is waiting for more typing.
                let limit = match name.as_str() { "Name search" => 350, "Photo search" => 2000, _ => 200 };
                rows.push(format!("| {name}, from the click to the answer | {took:.0} ms | {limit} ms |"));
            }
            rows.push(format!("| Most memory used, helpers included | {:.0} MB | 300 MB |", l.peak.load(Ordering::Relaxed) as f64 / 1e6));
            rows
        }) else {
            return;
        };
        for r in l {
            out.push_str(&r);
            out.push('\n');
        }
    });
    out
}
