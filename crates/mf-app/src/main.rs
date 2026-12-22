//! Basira: the window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mf_app::ai_files;
use mf_app::face_desk::FaceDesk;
use mf_app::lock::{check_new, Problem};
use mf_app::preview_cache::PreviewCache;
use mf_app::settings::{space_warning, Settings};
use mf_core::face_store::FaceStore;
use mf_core::grouping::Levels;
use mf_core::helper::{AiFiles, HelperCommand};
use mf_core::library::{Library, OpenError};
use mf_core::worker::{Order, Worker};
use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

slint::include_modules!();

mod faces_page;
mod library_view;
mod measure;
mod people_page;
mod send_page;
use library_view::View;

/// What the window keeps while it is open. It lives on the display thread only.
struct State {
    settings: Settings,
    worker: Option<Worker>,
    view: Option<View>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { settings: Settings::load(), worker: None, view: None });
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn main() {
    // Started as the helper: no window, no settings, only pictures.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(code) = mf_core::helper::run_if_asked(&args, &|_| {}) {
        std::process::exit(code);
    }

    std::thread::spawn(ai);

    // Software drawing works on every PC, old ones included. MF_RENDERER can choose another.
    let renderer = std::env::var("MF_RENDERER").unwrap_or_else(|_| "software".into());
    let _ = slint::BackendSelector::new().backend_name("winit".into()).renderer_name(renderer).select();

    measure::start();
    let ui = match App::new() {
        Ok(ui) => ui,
        Err(e) => {
            eprintln!("The window could not be opened: {e}");
            std::process::exit(1);
        }
    };
    with_state(|s| show_settings(&ui, &s.settings));
    ui.set_version(env!("CARGO_PKG_VERSION").into());

    ui.on_unlock({
        let ui = ui.as_weak();
        move |password| {
            let Some(ui) = ui.upgrade() else { return };
            let file = with_state(|s| s.settings.library_file());
            open_off_screen(&ui, file, password.to_string(), false);
        }
    });
    ui.on_create({
        let ui = ui.as_weak();
        move |password, repeat| {
            let Some(ui) = ui.upgrade() else { return };
            let words = ui.global::<Words>();
            match check_new(&password, &repeat) {
                Some(Problem::Different) => ui.set_lock_message(words.get_passwords_differ()),
                Some(Problem::TooShort) => ui.set_lock_message(words.get_too_short()),
                None => {
                    let file = with_state(|s| s.settings.library_file());
                    open_off_screen(&ui, file, password.to_string(), true);
                }
            }
        }
    });
    ui.on_add_folder({
        let ui = ui.as_weak();
        move || {
            pick(ui.clone(), Pick::Folder, |ui, path| {
                with_state(|s| {
                    if let Some(w) = &s.worker {
                        w.send(Order::AddRoot(path));
                    }
                });
                ui.set_has_folders(true);
            })
        }
    });
    ui.on_change_index_folder({
        let ui = ui.as_weak();
        move || {
            pick(ui.clone(), Pick::Folder, |ui, path| {
                with_state(|s| {
                    s.settings.index_dir = path;
                    let _ = s.settings.save();
                    show_settings(&ui, &s.settings);
                    // Another folder is another library: it needs its own password.
                    s.worker = None;
                    s.view = None;
                });
                lock(&ui);
            })
        }
    });
    ui.on_toggle_motion({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            with_state(|s| {
                s.settings.motion = !s.settings.motion;
                let _ = s.settings.save();
                ui.set_motion(s.settings.motion);
            });
        }
    });
    ui.on_lock_now({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            with_state(|s| {
                s.worker = None;
                s.view = None;
            });
            lock(&ui);
        }
    });

    // Pages: scrolling, opening and going back.
    fn on_view(ui: &App, f: impl FnOnce(&mut View, &App)) {
        with_state(|s| {
            if let Some(v) = &mut s.view {
                f(v, ui);
            }
        });
    }
    ui.on_scrolled({
        let ui = ui.as_weak();
        move |by| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.scrolled(ui, by)) }
    });
    ui.on_open_row({
        let ui = ui.as_weak();
        move |i| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.open_row(ui, i.max(0) as usize)) }
    });
    ui.on_open_tile({
        let ui = ui.as_weak();
        move |i| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.open_tile(ui, i.max(0) as usize)) }
    });
    ui.on_back({
        let ui = ui.as_weak();
        move || if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.back(ui)) }
    });
    ui.on_step({
        let ui = ui.as_weak();
        move |by| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.step(ui, by)) }
    });
    ui.on_jump({
        let ui = ui.as_weak();
        move |at| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.jump(ui, at)) }
    });
    ui.on_search_changed({
        let ui = ui.as_weak();
        move |text| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.search_changed(ui, &text)) }
    });
    ui.on_kind_chosen({
        let ui = ui.as_weak();
        move |k| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.kind_chosen(ui, k)) }
    });
    ui.on_choose_photo({
        let ui = ui.as_weak();
        move || pick(ui.clone(), Pick::Photo, search_photo)
    });
    ui.on_save_report({
        let ui = ui.as_weak();
        move || pick(ui.clone(), Pick::NewReport, save_report)
    });
    ui.on_pick_face({
        let ui = ui.as_weak();
        move |i| if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.pick_face(ui, i.max(0) as usize)) }
    });
    ui.on_faces_slid({
        let ui = ui.as_weak();
        move || if let Some(ui) = ui.upgrade() { on_view(&ui, |v, ui| v.faces_slid(ui)) }
    });
    // Connects a button of the People pages to its part of the view.
    macro_rules! on {
        ($on:ident, |$v:ident, $ui:ident $(, $arg:ident)*| $call:expr) => {
            ui.$on({
                let ui = ui.as_weak();
                move |$($arg),*| if let Some(ui) = ui.upgrade() { on_view(&ui, |$v, $ui| $call) }
            })
        };
    }
    on!(on_open_people, |v, ui| v.open_people(ui));
    on!(on_open_poster, |v, ui, i| v.open_poster(ui, i.max(0) as usize));
    on!(on_people_toggle_everyone, |v, ui| v.toggle_everyone(ui));
    on!(on_people_toggle_selecting, |v, ui| v.toggle_selecting(ui));
    on!(on_people_join, |v, ui| v.join_people(ui));
    on!(on_person_named, |v, ui, name| v.name_person(ui, &name));
    on!(on_person_answer, |v, ui, i, yes| v.answer_unsure(ui, i.max(0) as usize, yes));
    on!(on_person_see_unsure, |v, ui, i| v.see_unsure(ui, i.max(0) as usize));
    on!(on_person_toggle_selecting, |v, ui| v.toggle_selecting(ui));
    on!(on_person_choose, |v, ui, i| v.choose_face(ui, i.max(0) as usize));
    on!(on_person_not_this, |v, ui| v.move_chosen(ui, false));
    on!(on_person_new, |v, ui| v.move_chosen(ui, true));
    on!(on_person_all_correct, |v, ui| v.all_correct(ui));
    on!(on_question_answered, |v, ui, i| v.question_answered(ui, i.max(0) as usize));
    on!(on_undo, |v, ui| v.undo(ui));
    on!(on_toggle_faces, |v, ui| v.toggle_faces(ui));
    on!(on_delete_faces, |v, ui| v.delete_faces(ui));
    on!(on_open_found_person, |v, ui, i| v.open_found_person(ui, i.max(0) as usize));
    on!(on_open_matched_person, |v, ui| v.open_matched_person(ui));
    on!(on_group_toggle_choosing, |v, ui| v.toggle_choosing(ui));
    on!(on_send_open, |v, ui| v.open_send(ui));
    on!(on_send_whole_folder, |v, ui| v.send.whole_folder(ui));
    on!(on_send_stop, |v, _ui| v.send.stop());
    on!(on_send_changed, |v, ui| v.send.changed(ui));
    on!(on_send_closed, |v, _ui| v.send.closed());
    on!(on_send_show_qr, |v, ui| v.send.show_qr(ui));
    on!(on_send_not_now, |v, ui| v.send.not_now(ui));
    on!(on_send_stop_phone, |v, ui| v.send.stop_phone(ui));
    on!(on_send_other_address, |v, ui| v.send.other_address(ui));
    // Allowing sending to phones, in the panel the first time or in Settings.
    fn allow_phones(ui: &App, allowed: bool) {
        with_state(|s| {
            s.settings.send_to_phones = allowed;
            let _ = s.settings.save();
            ui.set_send_phones_allowed(allowed);
            if let Some(v) = &mut s.view {
                v.send.set_allowed(ui, allowed);
            }
        });
    }
    ui.on_send_allow({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            allow_phones(&ui, true);
            on_view(&ui, |v, ui| v.send.show_qr(ui));
        }
    });
    ui.on_toggle_send_phones({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            allow_phones(&ui, !ui.get_send_phones_allowed());
        }
    });
    on!(on_send_open_folder, |v, _ui| if let Some(folder) = v.send.folder() {
        std::thread::spawn(move || { let _ = open::that_detached(folder); });
    });
    ui.on_send_to_folder({
        let ui = ui.as_weak();
        move || pick(ui.clone(), Pick::Folder, |ui, path| on_view(&ui, |v, ui| v.send.copy_into(ui, path)))
    });
    // A picture dropped anywhere on the window is searched for.
    ui.window().on_winit_window_event({
        let ui = ui.as_weak();
        move |_, event| {
            if let WindowEvent::DroppedFile(path) = event {
                let (ui, path) = (ui.clone(), path.clone());
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = ui.upgrade() {
                        search_photo(ui, path);
                    }
                });
            }
            EventResult::Propagate
        }
    });
    ui.on_folder_first(|i| {
        with_state(|s| {
            let place = s.view.as_ref().and_then(|v| v.row_place(i.max(0) as usize));
            if let (Some((root, folder)), Some(w)) = (place, &s.worker) {
                w.send(Order::FolderFirst(root, folder));
            }
        })
    });
    ui.on_pause({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            with_state(|s| {
                if let Some(w) = &s.worker {
                    w.send(if w.progress().paused { Order::Resume } else { Order::Pause });
                }
            });
            ui.set_paused(!ui.get_paused());
        }
    });

    // Previews that arrived are drawn at once; the scan line changes at most once a second.
    let frames = slint::Timer::default();
    frames.start(slint::TimerMode::Repeated, Duration::from_millis(30), {
        let ui = ui.as_weak();
        move || if let Some(ui) = ui.upgrade() { {
            with_state(|s| {
                let Some(v) = &mut s.view else { return };
                v.tick(&ui);
                for order in v.people.take_orders() {
                    if let Some(w) = &s.worker {
                        w.send(order);
                    }
                }
            })
        } }
    });
    let seconds = slint::Timer::default();
    seconds.start(slint::TimerMode::Repeated, Duration::from_secs(1), {
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            with_state(|s| {
                let Some(p) = s.worker.as_ref().map(Worker::progress) else { return };
                if let Some(v) = &mut s.view {
                    v.progress(&ui, &p);
                }
            });
        }
    });

    dev_actions(&ui);
    if let Err(e) = ui.run() {
        eprintln!("The window stopped: {e}");
    }
    // The worker stops and finishes its current group of files before the app ends, and
    // corrections just made are saved.
    with_state(|s| {
        s.worker = None;
        if let Some(v) = s.view.take() {
            v.settle();
        }
    });
}

/// Looks for the person in this photo. Does nothing while the library is locked.
fn save_report(ui: App, path: PathBuf) {
    with_state(|s| {
        if let Some(v) = &mut s.view {
            v.save_report(&ui, path);
        }
    });
}

fn search_photo(ui: App, path: PathBuf) {
    with_state(|s| {
        if let Some(v) = &mut s.view {
            v.search_photo(&ui, path);
        }
    });
}

/// This program started as a helper, if the AI files are there. Helpers of the scan give way to
/// everything else.
fn helper(low_priority: bool) -> Option<HelperCommand> {
    Some(HelperCommand::new(std::env::current_exe().ok()?, ai()?, low_priority))
}

/// The AI files, if they are there and exactly those Basira was made with. The first call reads
/// all of them; it is made while the user types the password.
fn ai() -> Option<&'static AiFiles> {
    static AI: OnceLock<Option<AiFiles>> = OnceLock::new();
    AI.get_or_init(|| {
        let files = ai_files::find(std::env::current_exe().ok()?.parent()?)?;
        ai_files::check(&files).ok()?;
        Some(files)
    })
    .as_ref()
}

fn show_settings(ui: &App, settings: &Settings) {
    ui.set_first_run(!settings.library_file().exists());
    ui.set_index_folder(settings.index_dir.display().to_string().into());
    ui.set_space_warning(space_warning(&settings.index_dir).unwrap_or_default().into());
    ui.set_motion(settings.motion);
    ui.set_send_phones_allowed(settings.send_to_phones);
}

fn lock(ui: &App) {
    ui.set_panel("".into());
    ui.set_lock_message("".into());
    ui.set_scan_line("".into());
    ui.set_page("lock".into());
    ui.invoke_clear_lock();
}

/// Checks the password, or makes a new library, without holding up the window, then opens the
/// library page.
fn open_off_screen(ui: &App, file: PathBuf, password: String, create: bool) {
    ui.set_lock_busy(true);
    ui.set_lock_message("".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let opened = if create {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            Library::create(&file, &password)
        } else {
            Library::open(&file, &password)
        };
        // Waited for here, not on the display thread.
        let ai_ready = ai().is_some();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_lock_busy(false);
            match opened {
                Ok(lib) => {
                    let threads = if std::thread::available_parallelism().map_or(1, |n| n.get()) <= 2 { 1 } else { 2 };
                    let cache = PreviewCache::new(file.clone(), password.clone(), threads);
                    let searcher = mf_app::search_view::Searcher::start(file.clone(), password.clone());
                    let store: Arc<FaceStore> = Arc::default();
                    let levels = lib.levels().unwrap_or(Levels::DEFAULT);
                    let desk = FaceDesk::start(file.clone(), password.clone(), store.clone(), helper(false), levels);
                    let allowed = with_state(|s| s.settings.send_to_phones);
                    let send = send_page::SendPage::new(mf_app::send_desk::SendDesk::start(file.clone(), password.clone()), allowed);
                    let view = View::new(&ui, lib, cache, searcher, desk, send, levels, ai_ready);
                    with_state(|s| {
                        s.worker = Some(Worker::start_with(file, password, store, helper(true)));
                        s.view = Some(view);
                    });
                    ui.set_first_run(false);
                    ui.set_scan_line("".into());
                    ui.set_page("library".into());
                    measure::library_shown();
                }
                Err(OpenError::WrongPassword) => {
                    ui.set_lock_message(ui.global::<Words>().get_wrong_password());
                    ui.invoke_clear_lock();
                }
                Err(OpenError::Missing) => ui.set_first_run(true),
                Err(e) => ui.set_lock_message(e.to_string().into()),
            }
        });
    });
}

#[derive(Clone, Copy)]
enum Pick {
    Folder,
    Photo,
    NewReport,
}

/// Shows the system's dialog without holding up the window, then gives what was chosen to
/// `then` on the display thread.
fn pick(ui: slint::Weak<App>, what: Pick, then: fn(App, PathBuf)) {
    // Kinds that cannot be opened yet can still be chosen, so the app can say so.
    const PHOTOS: [&str; 22] = [
        "jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff", "cr2", "nef", "arw", "dng", "heic", "heif", "JPG", "JPEG",
        "PNG", "CR2", "NEF", "ARW", "DNG", "HEIC",
    ];
    std::thread::spawn(move || {
        let dialog = rfd::AsyncFileDialog::new();
        let picked = match what {
            Pick::Folder => pollster::block_on(dialog.pick_folder()),
            Pick::Photo => pollster::block_on(dialog.add_filter("Photos", &PHOTOS).pick_file()),
            Pick::NewReport => pollster::block_on(dialog.set_file_name("Basira accuracy report.txt").save_file()),
        };
        if let Some(folder) = picked {
            let path = folder.path().to_path_buf();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui.upgrade() {
                    then(ui, path);
                }
            });
        }
    });
}

/// For checking the screens during development. MF_TRY_PASSWORD types a password and presses
/// Open (or Create, with the same twice). MF_SCRIPT then runs steps separated by ";":
/// add:FOLDER, wait-idle, wait-scan, sleep:MS, open-row:N, open-tile:N, scroll:PIXELS,
/// panel:NAME, back, faces:on, photo:FILE, wait-faces, pick-face:N, slide:0..1, wait-answers,
/// send, choose-files, no-clean, send-to:FOLDER, wait-send,
/// the steps of the People pages below, snap:FILE.png and quit.
fn dev_actions(ui: &App) {
    let try_password = std::env::var("MF_TRY_PASSWORD").ok();
    let script: Vec<String> = std::env::var("MF_SCRIPT")
        .map(|s| s.split(';').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    if try_password.is_none() && script.is_empty() {
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(300), move || {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(p) = try_password {
            measure::unlock_pressed();
            if ui.get_first_run() {
                ui.invoke_create(p.clone().into(), p.into());
            } else {
                ui.invoke_unlock(p.into());
            }
        }
        run_script(ui.as_weak(), script, 0);
    });
}

fn run_script(weak: slint::Weak<App>, script: Vec<String>, at: usize) {
    slint::Timer::single_shot(Duration::from_millis(600), move || {
        let Some(ui) = weak.upgrade() else { return };
        let Some(step) = script.get(at) else { return };
        let (what, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
        let number = arg.parse::<f32>().unwrap_or(0.0);
        let mut next = at + 1;
        let progress = with_state(|s| s.worker.as_ref().map(Worker::progress));
        if std::env::var_os("MF_SCRIPT_LOG").is_some() {
            eprintln!("{:?} {step} {:?}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() % 1000), progress.as_ref().map(|p| (p.step, p.scans, p.faces_done, p.faces_total)));
        }
        match what {
            "add" => with_state(|s| {
                if let Some(w) = &s.worker {
                    w.send(Order::AddRoot(PathBuf::from(arg)));
                }
            }),
            "wait-idle" => {
                let done = progress.is_some_and(|p| {
                    p.step == mf_core::worker::Step::Idle && !p.roots.is_empty() && p.previewed + p.failed >= p.total_photos
                });
                if !done {
                    next = at;
                }
            }
            "wait-scan" => {
                if !progress.is_some_and(|p| p.step == mf_core::worker::Step::Previews) {
                    next = at;
                }
            }
            "wait-library" => {
                if ui.get_page() != "library" {
                    next = at;
                }
            }
            // Waits without holding up the window, so that answers are timed when they come.
            "sleep" => {
                let weak = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(number as u64), move || run_script(weak, script, next));
                return;
            }
            "open-row" => ui.invoke_open_row(number as i32),
            "open-tile" => ui.invoke_open_tile(number as i32),
            "scroll" => ui.invoke_scrolled(number),
            "panel" => ui.set_panel(arg.into()),
            "type" => {
                measure::asked("Name search");
                ui.set_search_text(arg.into());
                ui.invoke_search_changed(arg.into());
            }
            "back" => ui.invoke_back(),
            "faces" => with_state(|s| {
                if let Some(w) = &s.worker {
                    w.send(Order::Faces(arg == "on"));
                }
            }),
            "photo" => {
                measure::asked("Photo search");
                search_photo(ui.clone_strong(), PathBuf::from(arg));
            }
            "wait-faces" => {
                let done = progress.is_some_and(|p| p.step == mf_core::worker::Step::Idle && p.faces_total > 0 && p.faces_done >= p.faces_total);
                if !done || with_state(|s| s.view.as_ref().is_some_and(|v| v.faces.busy())) {
                    next = at;
                }
            }
            "pick-face" => ui.invoke_pick_face(number as i32),
            "wait-search" => {
                if with_state(|s| s.view.as_ref().is_some_and(|v| v.faces.busy())) {
                    next = at;
                }
            }
            "wait-answers" => {
                if with_state(|s| s.view.as_ref().is_some_and(|v| v.people.busy())) {
                    next = at;
                }
            }
            "people" => {
                measure::asked("People page");
                ui.invoke_open_people();
            }
            "everyone" => ui.invoke_people_toggle_everyone(),
            "several" => ui.invoke_people_toggle_selecting(),
            "poster" => {
                measure::asked("One person");
                ui.invoke_open_poster(number as i32);
            }
            "join" => ui.invoke_people_join(),
            "name" => ui.invoke_person_named(arg.into()),
            "yes" => ui.invoke_person_answer(number as i32, true),
            "no" => ui.invoke_person_answer(number as i32, false),
            "choose-photos" => ui.invoke_person_toggle_selecting(),
            "choose" => ui.invoke_person_choose(number as i32),
            "not-this" => ui.invoke_person_not_this(),
            "new-person" => ui.invoke_person_new(),
            "all-correct" => ui.invoke_person_all_correct(),
            "question" => ui.invoke_question_answered(number as i32),
            "undo" => ui.invoke_undo(),
            "toggle-faces" => ui.invoke_toggle_faces(),
            "delete-faces" => ui.invoke_delete_faces(),
            "accuracy" => save_report(ui.clone_strong(), PathBuf::from(arg)),
            "wait-question" => {
                if ui.get_question().is_empty() {
                    next = at;
                }
            }
            "matched-person" => ui.invoke_open_matched_person(),
            "send" => {
                measure::asked("Send panel");
                ui.invoke_send_open();
            }
            "choose-files" => ui.invoke_group_toggle_choosing(),
            "send-to" => with_state(|s| {
                if let Some(v) = &mut s.view {
                    v.send.copy_into(&ui, PathBuf::from(arg));
                }
            }),
            "no-clean" => ui.set_send_clean(false),
            "show-qr" => ui.invoke_send_show_qr(),
            "allow" => ui.invoke_send_allow(),
            "help" => ui.set_send_help_open(true),
            "wait-qr" => {
                if ui.get_send_state() == "starting" {
                    next = at;
                }
            }
            "stop-phone" => ui.invoke_send_stop_phone(),
            // For measuring a phone's download with another program. The key is never written.
            "link-file" => with_state(|s| {
                if let Some(v) = &s.view {
                    let _ = std::fs::write(arg, &v.send.link_without_key);
                }
            }),
            "wait-send" => {
                if ui.get_send_counting() || ui.get_send_state() == "copying" {
                    next = at;
                }
            }
            "slide" => {
                ui.set_faces_slider(number);
                ui.invoke_faces_slid();
            }
            "begin" => measure::begin(arg),
            "end" => measure::end(),
            // Scrolls smoothly, 12 px every 16 ms, for the given milliseconds.
            "glide" => {
                let steps = (number / 16.0).max(1.0) as u32;
                let done = std::rc::Rc::new(std::cell::Cell::new(0u32));
                let timer = std::rc::Rc::new(slint::Timer::default());
                let (w, t2) = (ui.as_weak(), timer.clone());
                timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
                    let Some(ui) = w.upgrade() else { return };
                    ui.invoke_scrolled(12.0);
                    done.set(done.get() + 1);
                    if done.get() >= steps {
                        t2.stop();
                        run_script(ui.as_weak(), script.clone(), next);
                    }
                });
                std::mem::forget(timer);
                return;
            }
            "wait-results" => {
                if ui.get_page() != "search" || with_state(|s| s.view.as_ref().is_some_and(|v| v.searching())) {
                    next = at;
                }
            }
            "report" => {
                let text = measure::report();
                println!("{text}");
                if !arg.is_empty() {
                    let _ = std::fs::write(arg, text);
                }
            }
            "snap" => {
                if let Ok(shot) = ui.window().take_snapshot() {
                    let _ = image::RgbaImage::from_raw(shot.width(), shot.height(), shot.as_bytes().to_vec())
                        .map(|img| img.save(arg));
                }
            }
            "quit" => {
                let _ = ui.hide();
                let _ = slint::quit_event_loop();
                return;
            }
            _ => eprintln!("Unknown script step: {step}"),
        }
        run_script(ui.as_weak(), script, next);
    });
}
