//! Fills the library, group and photo pages from the library, drawing only what is visible.

use crate::{App, Fact, PosterItem, RowItem, TileItem, YearMark};
use crate::faces_page::Faces;
use crate::people_page::People;
use crate::send_page::SendPage;
use mf_core::chosen::What;
use mf_app::face_desk::FaceDesk;
use mf_app::faces_view::{corners, lit_months};
use mf_app::preview_cache::PreviewCache;
use mf_app::search_view::{SearchRequest, SearchResult, Searcher};
use mf_core::library::KindFilter;
use std::time::{Duration, Instant};
use mf_core::dates::civil;
use mf_core::grid::Grid;
use mf_core::grouping::Levels;
use mf_core::library::{DateSource, FileRow, Kind, Library, State};
use mf_core::rows::{library_rows, month_counts, month_name, month_of, row_files, rows_before_month, ClosedRow};
use mf_core::worker::{Progress, Step};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

// The same sizes as Sizes in library.slint.
const COVER: f64 = 446.0;
const ROWS_TOP: f64 = 470.0;
pub(crate) const ROW: f64 = 153.0;
pub(crate) const END: f64 = 150.0;
const SEARCH_TOP: f64 = 84.0;
/// The line of people above the files found.
const PEOPLE_LINE: f64 = 124.0;
/// Results appear this long after the last key press.
const SEARCH_DELAY: Duration = Duration::from_millis(150);
const TILE_H: f32 = 112.0;
pub(crate) const EDGE: f32 = 36.0;
const GROUP_TOP: f32 = 136.0;
/// Rows and files are read from the library in pages of this many.
const PAGE: usize = 50;
const FILE_PAGE: usize = 200;

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// "14 June 2019", "12–14 June 2019" or "30 May – 2 June 2019".
pub fn date_span(first: i64, last: i64) -> String {
    let (y1, m1, d1) = civil(first);
    let (y2, m2, d2) = civil(last);
    let month = |m: i64| MONTHS[(m - 1).clamp(0, 11) as usize];
    if (y1, m1, d1) == (y2, m2, d2) {
        format!("{d1} {} {y1}", month(m1))
    } else if (y1, m1) == (y2, m2) {
        format!("{d1}–{d2} {} {y1}", month(m1))
    } else if y1 == y2 {
        format!("{d1} {} – {d2} {} {y1}", month(m1), month(m2))
    } else {
        format!("{d1} {} {y1} – {d2} {} {y2}", month(m1), month(m2))
    }
}

/// "14 June 2019, 10:32"
pub fn date_time(t: i64) -> String {
    let (y, m, d) = civil(t);
    let secs = t.rem_euclid(86_400);
    format!("{d} {} {y}, {:02}:{:02}", MONTHS[(m - 1).clamp(0, 11) as usize], secs / 3600, secs / 60 % 60)
}

/// "820 KB", "2.4 MB", "1.2 GB"
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1e6 {
        format!("{:.0} KB", (b / 1e3).max(1.0))
    } else if b < 1e9 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.1} GB", b / 1e9)
    }
}

/// "120,400"
pub fn count_text(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(crate) fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count_text(n), if n == 1 { one } else { many })
}

fn total(row: &ClosedRow) -> u64 {
    row.photos + row.videos + row.documents + row.others
}

fn counts(row: &ClosedRow) -> String {
    let mut parts = Vec::new();
    for (n, one, many) in [
        (row.photos, "photo", "photos"),
        (row.videos, "video", "videos"),
        (row.documents, "document", "documents"),
        (row.others, "other file", "other files"),
    ] {
        if n > 0 {
            parts.push(plural(n, one, many));
        }
    }
    parts.push(size_text(row.size));
    parts.join(" · ")
}

fn date_source(s: DateSource) -> &'static str {
    match s {
        DateSource::Inside => "from the photo",
        DateSource::Name => "from the file name",
        DateSource::File => "file date, uncertain",
    }
}

fn file_kind(f: &FileRow) -> String {
    match f.name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 5 => ext.to_uppercase(),
        _ => match f.kind {
            Kind::Photo => "Photo".into(),
            Kind::Video => "Video".into(),
            Kind::Document => "Document".into(),
            Kind::Other => "File".into(),
        },
    }
}

fn note(f: &FileRow) -> &'static str {
    match f.state {
        State::Offline => "Drive not connected",
        State::Failed => "Could not be read",
        State::CloudOnly => "Only in the cloud",
        State::Ok => "",
    }
}

/// Changes only the entries that differ, and the length when needed.
pub(crate) fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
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

struct Group {
    row: ClosedRow,
    count: usize,
    files: HashMap<usize, Vec<FileRow>>,
    /// Only these files, with the face looked for, instead of the whole row.
    matches: Option<Vec<(FileRow, [f32; 4])>>,
    scroll: f64,
    /// The page the group was opened from.
    from: SharedString,
    /// "Choose files" is open, and the keys of the files ticked.
    choosing: bool,
    chosen: HashSet<i64>,
}

pub struct View {
    pub(crate) lib: Library,
    pub(crate) cache: PreviewCache,
    pub(crate) desk: Rc<FaceDesk>,
    pub(crate) faces: Faces,
    pub(crate) people: People,
    pub(crate) send: SendPage,
    rows: HashMap<usize, Vec<ClosedRow>>,
    row_count: usize,
    scroll: f64,
    group: Option<Group>,
    photo: Option<usize>,
    months: Vec<(i64, u64)>,
    drawn: Option<(SharedString, i64, i64, u32, u32, u64)>,
    pub(crate) version: u64,
    /// The user wants faces found, and has been asked.
    pub(crate) faces_on: bool,
    pub(crate) faces_answered: bool,
    /// The AI files are there and unchanged.
    pub(crate) ai_ready: bool,
    deleted: u64,
    last_changed: u64,
    row_model: Rc<VecModel<RowItem>>,
    tile_model: Rc<VecModel<TileItem>>,
    month_model: Rc<VecModel<f32>>,
    lit_model: Rc<VecModel<bool>>,
    found_model: Rc<VecModel<PosterItem>>,
    year_model: Rc<VecModel<YearMark>>,
    system: Option<sysinfo::System>,
    searcher: Searcher,
    search_text: String,
    search_kind: i32,
    ask_at: Option<Instant>,
    found: Option<(SearchRequest, SearchResult)>,
    search_scroll: f64,
    search_model: Rc<VecModel<RowItem>>,
    scanning: bool,
    checked: f32,
}

fn kind_filter(i: i32) -> KindFilter {
    match i {
        1 => KindFilter::Only(Kind::Photo),
        2 => KindFilter::Only(Kind::Video),
        3 => KindFilter::Only(Kind::Document),
        4 => KindFilter::Only(Kind::Other),
        _ => KindFilter::All,
    }
}

impl View {
    #[allow(clippy::too_many_arguments)]
    pub fn new(ui: &App, lib: Library, cache: PreviewCache, searcher: Searcher, desk: FaceDesk, send: SendPage, levels: Levels, ai_ready: bool) -> View {
        let faces_on = lib.faces_on().unwrap_or(false);
        let faces_answered = lib.faces_answered().unwrap_or(true);
        ui.set_faces_on(faces_on);
        let desk = Rc::new(desk);
        let faces = Faces::new(ui, desk.clone(), levels);
        let people = People::new(ui, desk.clone());
        let search_model = Rc::new(VecModel::default());
        ui.set_search_rows(ModelRc::from(search_model.clone()));
        let row_model = Rc::new(VecModel::default());
        let tile_model = Rc::new(VecModel::default());
        let month_model = Rc::new(VecModel::default());
        let year_model = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(row_model.clone()));
        let lit_model = Rc::new(VecModel::default());
        ui.set_months_lit(ModelRc::from(lit_model.clone()));
        let found_model = Rc::new(VecModel::default());
        ui.set_search_people(ModelRc::from(found_model.clone()));
        ui.set_tiles(ModelRc::from(tile_model.clone()));
        ui.set_months(ModelRc::from(month_model.clone()));
        ui.set_years(ModelRc::from(year_model.clone()));
        let mut view = View {
            lib,
            cache,
            desk,
            faces,
            people,
            send,
            faces_on,
            faces_answered,
            ai_ready,
            deleted: 0,
            rows: HashMap::new(),
            row_count: 0,
            scroll: 0.0,
            group: None,
            photo: None,
            months: Vec::new(),
            drawn: None,
            version: 0,
            last_changed: u64::MAX,
            row_model,
            tile_model,
            month_model,
            lit_model,
            found_model,
            year_model,
            system: sysinfo::System::new().ok(),
            searcher,
            search_text: String::new(),
            search_kind: 0,
            ask_at: None,
            found: None,
            search_scroll: 0.0,
            search_model,
            scanning: false,
            checked: 1.0,
        };
        view.reload(ui);
        view.show_faces_note(ui, "".into());
        view
    }

    /// Reads the row count and timeline again after the scan saved new results.
    fn reload(&mut self, ui: &App) {
        self.rows.clear();
        self.row_count = self.lib.row_count().unwrap_or(0);
        if let Some(g) = &mut self.group {
            g.files.clear();
        }
        self.months = month_counts(&self.lib).unwrap_or_default();
        self.cache.retry_missing();
        self.version += 1;
        // The timeline: one bar per month from the first to the last, with a line at each year.
        let (Some(first), Some(last)) = (self.months.first(), self.months.last()) else {
            update(&self.month_model, Vec::new());
            update(&self.year_model, Vec::new());
            return;
        };
        let (first, last) = (first.0, last.0);
        let span = (last - first + 1).clamp(1, 1200);
        let most = self.months.iter().map(|m| m.1).max().unwrap_or(1).max(1) as f32;
        let mut bars = vec![0.0f32; span as usize];
        for (m, n) in &self.months {
            if let Some(bar) = bars.get_mut((m - first) as usize) {
                // Square root, so quiet months still show.
                *bar = ((*n as f32) / most).sqrt().max(0.04);
            }
        }
        let years: Vec<YearMark> = (first..first + span)
            .filter(|m| m.rem_euclid(12) == 0 || *m == first)
            .filter(|_| span > 1)
            .map(|m| YearMark { x: (m - first) as f32 / span as f32, label: m.div_euclid(12).to_string().into() })
            .collect();
        update(&self.month_model, bars);
        update(&self.year_model, years);
        let _ = ui;
    }

    fn row(&mut self, i: usize) -> Option<ClosedRow> {
        let page = i / PAGE;
        if !self.rows.contains_key(&page) {
            let rows = library_rows(&self.lib, page * PAGE, PAGE).unwrap_or_default();
            self.rows.insert(page, rows);
        }
        self.rows.get(&page)?.get(i % PAGE).cloned()
    }

    fn file(&mut self, i: usize) -> Option<FileRow> {
        let g = self.group.as_mut()?;
        if let Some(m) = &g.matches {
            return m.get(i).map(|f| f.0.clone());
        }
        let page = i / FILE_PAGE;
        if !g.files.contains_key(&page) {
            let files = row_files(&self.lib, &g.row, page * FILE_PAGE, FILE_PAGE).unwrap_or_default();
            g.files.insert(page, files);
        }
        g.files.get(&page)?.get(i % FILE_PAGE).cloned()
    }

    /// Where the face looked for is in the group's file, as shares of the picture.
    fn face_place(&self, i: usize) -> Option<[f32; 4]> {
        Some(self.group.as_ref()?.matches.as_ref()?.get(i)?.1)
    }

    fn search_top(&self) -> f64 {
        SEARCH_TOP + if self.found.as_ref().is_some_and(|f| !f.1.people.is_empty()) { PEOPLE_LINE } else { 0.0 }
    }

    /// Waits for corrections to be saved, before the program ends.
    pub fn settle(&self) {
        self.desk.settle(Duration::from_secs(5));
    }

    pub fn open_found_person(&mut self, ui: &App, i: usize) {
        if let Some(id) = self.found.as_ref().and_then(|f| f.1.people.get(i)).map(|p| p.id) {
            self.open_person(ui, id);
        }
    }

    pub fn open_matched_person(&mut self, ui: &App) {
        if let Some(id) = self.faces.matched_person() {
            self.open_person(ui, id);
        }
    }

    pub(crate) fn close_group(&mut self) {
        self.group = None;
        self.photo = None;
    }

    fn library_height(&self) -> f64 {
        ROWS_TOP + self.row_count as f64 * ROW + END
    }

    pub fn scrolled(&mut self, ui: &App, by: f32) {
        let view_h = ui.get_page_height() as f64;
        match ui.get_page().as_str() {
            "library" => {
                let most = (self.library_height() - view_h).max(0.0);
                self.scroll = (self.scroll + by as f64).clamp(0.0, most);
            }
            "search" => {
                let rows = self.found.as_ref().map_or(0, |f| f.1.rows.len());
                let most = (self.search_top() + rows as f64 * ROW + END - view_h).max(0.0);
                self.search_scroll = (self.search_scroll + by as f64).clamp(0.0, most);
            }
            "faces" => self.faces.scrolled(by as f64, view_h),
            "people" => self.scroll_people(by as f64, ui.get_page_width(), view_h as f32),
            "person" => self.scroll_person(by as f64, ui.get_page_width(), view_h as f32),
            "group" => {
                let width = ui.get_page_width() - 2.0 * EDGE;
                if let Some(g) = &mut self.group {
                    let most = (Grid::new(g.count, width).height() - (view_h - GROUP_TOP as f64)).max(0.0);
                    g.scroll = (g.scroll + by as f64).clamp(0.0, most);
                }
            }
            _ => {}
        }
        self.draw(ui);
    }

    pub fn open_row(&mut self, ui: &App, i: usize) {
        if matches!(ui.get_page().as_str(), "faces" | "person") {
            let m = if ui.get_page() == "faces" { self.faces.row(i) } else { self.people.row(i) };
            if let Some(m) = m {
                self.open_group(ui, m.row, Some(m.files));
            }
            return;
        }
        let row = if ui.get_page() == "search" {
            self.found.as_ref().and_then(|f| f.1.rows.get(i).cloned())
        } else {
            self.row(i)
        };
        let Some(row) = row else { return };
        self.open_group(ui, row, None);
    }

    pub(crate) fn open_group(&mut self, ui: &App, row: ClosedRow, matches: Option<Vec<(FileRow, [f32; 4])>>) {
        ui.set_group_title(row.title.clone().into());
        ui.set_group_sub(format!("{} · {}", date_span(row.first, row.last), counts(&row)).into());
        let from = ui.get_page();
        ui.set_group_back(match from.as_str() { "library" => "Library", "person" => "Back", _ => "Back to results" }.into());
        let count = matches.as_ref().map_or(total(&row) as usize, Vec::len);
        self.group = Some(Group { count, row, files: HashMap::new(), matches, scroll: 0.0, from, choosing: false, chosen: HashSet::new() });
        ui.set_group_choosing(false);
        ui.set_group_chosen(0);
        ui.set_page("group".into());
        self.draw(ui);
    }

    pub fn open_tile(&mut self, ui: &App, i: usize) {
        let Some(file) = self.file(i) else { return };
        if let Some(g) = self.group.as_mut().filter(|g| g.choosing) {
            if !g.chosen.remove(&file.key) {
                g.chosen.insert(file.key);
            }
            ui.set_group_chosen(g.chosen.len() as i32);
            self.draw(ui);
            return;
        }
        if file.kind == Kind::Photo && file.state != State::Offline {
            self.photo = Some(i);
            ui.set_page("photo".into());
            self.draw(ui);
        } else if file.state == State::Ok {
            // Other files open in their usual program, without holding up the window.
            if let Ok(path) = self.lib.full_path(&file) {
                std::thread::spawn(move || {
                    let _ = open::that_detached(path);
                });
            }
        }
    }

    pub fn back(&mut self, ui: &App) {
        match ui.get_page().as_str() {
            "photo" => ui.set_page("group".into()),
            page @ ("group" | "person") => {
                let from = if page == "group" {
                    self.group.take().map_or("library".into(), |g| g.from)
                } else {
                    let from = self.people.from();
                    self.people.close_person();
                    from
                };
                let gone = match from.as_str() {
                    "search" => self.found.is_none() || self.search_text.trim().is_empty(),
                    "faces" => !self.faces.is_open(),
                    _ => false,
                };
                ui.set_page(if gone { "library".into() } else { from });
            }
            _ => {
                self.group = None;
                ui.set_page("library".into());
            }
        }
        self.photo = None;
        self.draw(ui);
    }

    /// The next or previous photo of the group.
    pub fn step(&mut self, ui: &App, by: i32) {
        let (Some(at), Some(count)) = (self.photo, self.group.as_ref().map(|g| g.count)) else { return };
        let mut i = at as i64;
        loop {
            i += by.signum() as i64;
            if i < 0 || i >= count as i64 {
                return;
            }
            if self.file(i as usize).is_some_and(|f| f.kind == Kind::Photo) {
                self.photo = Some(i as usize);
                self.draw(ui);
                return;
            }
        }
    }

    /// Jumps to the month at this share of the timeline.
    pub fn jump(&mut self, ui: &App, share: f32) {
        let (Some(first), Some(last)) = (self.months.first(), self.months.last()) else { return };
        let span = (last.0 - first.0 + 1).clamp(1, 1200);
        let month = first.0 + ((share.clamp(0.0, 0.999) * span as f32) as i64);
        let before = rows_before_month(&self.lib, month).unwrap_or(0);
        self.group = None;
        self.photo = None;
        ui.set_page("library".into());
        let view_h = ui.get_page_height() as f64;
        let most = (self.library_height() - view_h).max(0.0);
        self.scroll = (ROWS_TOP + before as f64 * ROW).min(most);
        self.draw(ui);
    }

    /// Takes in previews that arrived and draws again if anything changed. Called often.
    pub fn tick(&mut self, ui: &App) {
        if self.ask_at.is_some_and(|t| Instant::now() >= t) {
            self.ask_at = None;
            self.searcher.ask(SearchRequest { text: self.search_text.clone(), kind: kind_filter(self.search_kind) });
        }
        if let Some((req, result)) = self.searcher.answer() {
            if req.text == self.search_text && !self.search_text.trim().is_empty() {
                self.found = Some((req, result));
                crate::measure::answered("Name search");
                self.search_scroll = 0.0;
                self.version += 1;
                if matches!(ui.get_page().as_str(), "library" | "search" | "faces" | "people" | "person") {
                    ui.set_page("search".into());
                }
            }
        }
        self.send.tick(ui);
        let answers = self.desk.answers();
        // Both must see them.
        if self.faces.tick(ui, &answers) | self.people.tick(ui, &answers) {
            self.version += 1;
        }
        let arrived = self.cache.collect();
        let page = ui.get_page();
        let scroll = match page.as_str() {
            "group" => self.group.as_ref().map_or(0.0, |g| g.scroll),
            "photo" => self.photo.unwrap_or(0) as f64,
            "search" => self.search_scroll,
            "faces" => self.faces.scroll(),
            "people" => self.people.scroll(),
            "person" => self.people.person_scroll(),
            _ => self.scroll,
        };
        let now = (page, scroll as i64, 0, ui.get_page_width() as u32, ui.get_page_height() as u32, self.version);
        if arrived || self.drawn.as_ref() != Some(&now) {
            self.draw(ui);
        }
    }

    /// The scan's progress, once a second.
    pub fn progress(&mut self, ui: &App, p: &Progress) {
        // New files may match the search on screen: search again once the scan saved more.
        if p.changed != self.last_changed && !self.search_text.trim().is_empty() && self.ask_at.is_none() {
            self.ask_at = Some(Instant::now());
        }
        if p.changed != self.last_changed {
            self.last_changed = p.changed;
            self.people.saved_more();
            self.reload(ui);
        }
        ui.set_has_folders(!p.roots.is_empty());
        self.faces_answered |= p.faces_on;
        if p.faces_deleted != self.deleted {
            self.deleted = p.faces_deleted;
            self.show_faces_note(ui, ui.global::<crate::Words>().get_deleted());
        } else if let Some(fault) = &p.faces_fault {
            self.show_faces_note(ui, fault.as_str().into());
        }
        // Once per library, when there is something to look at and nothing else is asked.
        let free = ui.get_page() == "library" && ui.get_question().is_empty() && ui.get_panel().is_empty();
        if !self.faces_answered && self.ai_ready && free && p.total_photos > 0 {
            self.faces_answered = true;
            self.ask_about_faces(ui, None);
        }
        let scanning = p.step != Step::Idle;
        let checked = p.checked_share(None);
        if (scanning, (checked * 100.0) as i32) != (self.scanning, (self.checked * 100.0) as i32) {
            self.version += 1;
        }
        self.scanning = scanning;
        if self.faces.progress(p) {
            self.version += 1;
        }
        self.checked = checked;
        ui.set_paused(p.paused);
        ui.set_scanning(p.step != Step::Idle);
        ui.set_scan_line(scan_line(p).into());
        if ui.get_panel() == "scan" {
            let memory = self.memory();
            let details: Vec<Fact> = details(p, memory).into_iter().map(|(l, v)| Fact { label: l.into(), value: v.into() }).collect();
            ui.set_details(ModelRc::new(VecModel::from(details)));
        }
    }

    fn memory(&mut self) -> Option<u64> {
        let me = sysinfo::get_current_pid().ok()?;
        let system = self.system.as_mut()?;
        // With the helpers, which are part of Basira too.
        let mut all = vec![me];
        all.extend(mf_core::helper::helper_ids().into_iter().map(sysinfo::Pid::from_u32));
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&all), true);
        system.process(me)?;
        Some(all.iter().filter_map(|id| system.process(*id)).map(|p| p.memory()).sum())
    }

    pub fn draw(&mut self, ui: &App) {
        let page = ui.get_page();
        let (w, h) = (ui.get_page_width(), ui.get_page_height());
        // A person's months light up on the timeline, on their page and in what is opened from it.
        let lit = match (page.as_str(), self.months.first()) {
            ("person", Some(first)) => lit_months(first.0, self.month_model.row_count(), &self.person_months()),
            _ => Vec::new(),
        };
        update(&self.lit_model, lit);
        let scale = ui.window().scale_factor();
        let px = |v: f32| (v * scale).round().max(1.0) as u32;
        match page.as_str() {
            "library" => self.draw_library(ui, w, h, &px),
            "group" => self.draw_group(w, h, &px),
            "photo" => self.draw_photo(ui, &px),
            "search" => self.draw_search(ui, w, h, &px),
            "faces" => self.draw_faces(ui, w, h, &px),
            "people" => self.draw_people(ui, w, h, &px),
            "person" => self.draw_person(ui, w, h, &px),
            _ => {}
        }
        let scroll = match page.as_str() {
            "group" => self.group.as_ref().map_or(0.0, |g| g.scroll),
            "photo" => self.photo.unwrap_or(0) as f64,
            "search" => self.search_scroll,
            "faces" => self.faces.scroll(),
            "people" => self.people.scroll(),
            "person" => self.people.person_scroll(),
            _ => self.scroll,
        };
        self.drawn = Some((page, scroll as i64, 0, w as u32, h as u32, self.version));
    }

    fn draw_library(&mut self, ui: &App, w: f32, h: f32, px: &dyn Fn(f32) -> u32) {
        let most = (self.library_height() - h as f64).max(0.0);
        self.scroll = self.scroll.clamp(0.0, most);
        let scroll = self.scroll;
        ui.set_cover_y(-scroll.min(10_000.0) as f32);
        match self.row(0) {
            Some(first) => {
                ui.set_has_cover(true);
                if scroll < COVER {
                    if let Some(img) = first.cover_key.and_then(|k| self.cache.get_cover(k, px(w), px(COVER as f32))) {
                        ui.set_cover(img);
                    }
                }
                ui.set_cover_title(first.title.clone().into());
                ui.set_cover_sub(date_span(first.first, first.last).into());
                ui.set_cover_counts(counts(&first).into());
            }
            None => ui.set_has_cover(false),
        }
        let first = (((scroll - ROWS_TOP) / ROW).floor().max(0.0) as usize).min(self.row_count);
        let last = (((scroll + h as f64 - ROWS_TOP) / ROW).ceil().max(0.0) as usize).min(self.row_count);
        let mut items = Vec::new();
        for i in first..last {
            let Some(row) = self.row(i) else { continue };
            items.push(self.strip(i, &row, &[], ROWS_TOP + i as f64 * ROW - scroll, w, px));
        }
        update(&self.row_model, items);
        ui.set_end_y((ROWS_TOP + self.row_count as f64 * ROW - scroll) as f32);

        // Where the top of the screen is, on the timeline and in words.
        let top = (((scroll - ROWS_TOP) / ROW).max(0.0) as usize).min(self.row_count.saturating_sub(1));
        if let (Some(row), Some(firstm), Some(lastm)) = (self.row(top), self.months.first(), self.months.last()) {
            let span = (lastm.0 - firstm.0 + 1).max(1);
            let month = month_of(row.first);
            ui.set_cursor(((month - firstm.0) as f32 + 0.5) / span as f32);
            let files = self.months.iter().find(|m| m.0 == month).map_or(0, |m| m.1);
            ui.set_place(format!("{}, {}", month_name(month), plural(files, "file", "files")).into());
        } else {
            ui.set_place("".into());
        }
    }

    /// A search is waiting to run or for its answer.
    pub fn searching(&self) -> bool {
        self.ask_at.is_some() || self.found.as_ref().is_none_or(|f| f.0.text != self.search_text)
    }

    pub fn search_changed(&mut self, ui: &App, text: &str) {
        self.search_text = text.to_string();
        if text.trim().is_empty() {
            self.ask_at = None;
            self.found = None;
            if ui.get_page() == "search" {
                ui.set_page("library".into());
            }
        } else {
            self.ask_at = Some(Instant::now() + SEARCH_DELAY);
        }
        self.draw(ui);
    }

    pub fn kind_chosen(&mut self, ui: &App, kind: i32) {
        self.search_kind = kind;
        ui.set_search_kind(kind);
        self.ask_at = Some(Instant::now());
        self.draw(ui);
    }

    /// The added location and folder of a search result's row, for "Search this folder first".
    pub fn row_place(&self, i: usize) -> Option<(i64, String)> {
        let row = self.found.as_ref()?.1.rows.get(i)?;
        Some((row.root, row.folder.clone()))
    }

    /// `faces`: the row's files with the face looked for, which its previews then show.
    pub(crate) fn strip(&mut self, i: usize, row: &ClosedRow, faces: &[(FileRow, [f32; 4])], y: f64, w: f32, px: &dyn Fn(f32) -> u32) -> RowItem {
        let strip_x = if w < 820.0 { 16.0 } else { 332.0 };
        let tile_w = (w - strip_x) / 6.0 - 3.0;
        let mut pictures: Vec<Image> =
            row.preview_keys.iter().map(|k| {
                let face = faces.iter().find(|f| f.0.key == *k).map(|f| f.1);
                self.cache.get_shaped(*k, px(tile_w), px(TILE_H), face).map(|p| p.0).unwrap_or_default()
            }).collect();
        pictures.resize(5, Image::default());
        let shown = row.preview_keys.len() as u64;
        let more = total(row).saturating_sub(shown);
        let mut clue = if row.folder.is_empty() { "Top folder".to_string() } else { row.folder.clone() };
        if row.uncertain_dates {
            clue.push_str(" · some dates uncertain");
        }
        RowItem {
            index: i as i32,
            y: y as f32,
            title: row.title.clone().into(),
            sub: format!("{} · {}", date_span(row.first, row.last), plural(total(row), "file", "files")).into(),
            clue: clue.into(),
            more: if more > 0 { format!("+{}", count_text(more)).into() } else { "Open".into() },
            p0: pictures[0].clone(),
            p1: pictures[1].clone(),
            p2: pictures[2].clone(),
            p3: pictures[3].clone(),
            p4: pictures[4].clone(),
            shown: shown as i32,
        }
    }

    fn draw_search(&mut self, ui: &App, w: f32, h: f32, px: &dyn Fn(f32) -> u32) {
        let Some((_, result)) = self.found.clone() else { return };
        let checked = if self.scanning {
            format!(" · Checked {:.0}% of your folders", (self.checked * 100.0).floor())
        } else {
            String::new()
        };
        let found = if result.truncated {
            format!("The newest {} files found", count_text(result.total as u64))
        } else {
            plural(result.total as u64, "file found", "files found")
        };
        ui.set_search_header(format!("{found}{checked}").into());
        let empty = match (result.total, self.scanning) {
            (0, _) if !result.people.is_empty() => "",
            (0, true) => "No files named like this yet. Checking continues.",
            (0, false) => "No files named like this yet.",
            _ => "",
        };
        ui.set_search_empty(empty.into());
        let scroll = self.search_scroll;
        let top = self.search_top();
        let people = self.found_people(ui, &result.people, SEARCH_TOP + 10.0 - scroll, w, px);
        update(&self.found_model, people);
        let first = (((scroll - top) / ROW).floor().max(0.0) as usize).min(result.rows.len());
        let last = (((scroll + h as f64 - top) / ROW).ceil().max(0.0) as usize).min(result.rows.len());
        let items: Vec<RowItem> = (first..last)
            .map(|i| self.strip(i, &result.rows[i], &[], top + i as f64 * ROW - scroll, w, px))
            .collect();
        update(&self.search_model, items);
    }

    fn draw_group(&mut self, w: f32, h: f32, px: &dyn Fn(f32) -> u32) {
        let Some(g) = &self.group else { return };
        let grid = Grid::new(g.count, w - 2.0 * EDGE);
        let tiles = grid.visible(g.scroll, h - GROUP_TOP);
        let mut items = Vec::new();
        for t in tiles {
            let Some(f) = self.file(t.index) else { continue };
            let is_photo = f.kind == Kind::Photo;
            let place = self.face_place(t.index);
            let shaped = if is_photo { self.cache.get_shaped(f.key, px(t.w), px(t.h), place) } else { None };
            // The marks come with the picture, never before it.
            let mark = shaped.as_ref().and_then(|(_, shape)| corners(place?, *shape, (t.w, t.h), true));
            let [fx, fy, fw, fh] = mark.unwrap_or_default();
            let picture = shaped.map(|p| p.0).unwrap_or_default();
            items.push(TileItem {
                index: t.index as i32,
                x: t.x,
                y: t.y,
                w: t.w,
                h: t.h,
                picture,
                is_photo,
                kind: file_kind(&f).into(),
                name: f.name.clone().into(),
                info: format!("{} · {} · {}", f.name, date_time(f.taken_at), size_text(f.size)).into(),
                note: note(&f).into(),
                dim: f.state == State::Offline,
                marked: mark.is_some(),
                chosen: self.group.as_ref().is_some_and(|g| g.chosen.contains(&f.key)),
                fx,
                fy,
                fw,
                fh,
            });
        }
        update(&self.tile_model, items);
    }

    /// "Choose files" on the group page, on or off.
    pub fn toggle_choosing(&mut self, ui: &App) {
        if let Some(g) = &mut self.group {
            g.choosing = !g.choosing;
            g.chosen.clear();
            ui.set_group_choosing(g.choosing);
            ui.set_group_chosen(0);
        }
        self.draw(ui);
    }

    /// What the Send button of the page on the screen sends.
    pub fn send_what(&mut self, ui: &App) -> Option<What> {
        match ui.get_page().as_str() {
            "group" => {
                let g = self.group.as_ref()?;
                if g.choosing {
                    return (!g.chosen.is_empty()).then(|| What::Files(g.chosen.iter().copied().collect()));
                }
                Some(match &g.matches {
                    Some(m) => What::Files(m.iter().map(|f| f.0.key).collect()),
                    None => What::Event(g.row.clone()),
                })
            }
            "photo" => Some(What::Files(vec![self.photo.and_then(|i| self.file(i))?.key])),
            "search" => {
                let (req, _) = self.found.as_ref()?;
                Some(What::Search { text: req.text.clone(), kind: req.kind })
            }
            "faces" => Some(What::Files(self.faces.shown_files())),
            "person" => self.people.send_what(),
            _ => None,
        }
    }

    pub fn open_send(&mut self, ui: &App) {
        if let Some(what) = self.send_what(ui) {
            self.send.open(ui, what);
        }
    }

    fn draw_photo(&mut self, ui: &App, px: &dyn Fn(f32) -> u32) {
        let Some(f) = self.photo.and_then(|i| self.file(i)) else { return };
        let aside = (ui.get_page_width() * 0.34).min(380.0);
        let (w, h) = (ui.get_page_width() - aside - 48.0, ui.window().size().to_logical(ui.window().scale_factor()).height - 48.0);
        let place = self.photo.and_then(|i| self.face_place(i));
        let mut mark = None;
        if let Some(img) = self.cache.get_whole(f.key, px(w), px(h)) {
            let size = img.size();
            mark = place.and_then(|p| corners(p, (size.width as f32, size.height as f32), (w, h), false));
            ui.set_photo(img);
        } else if let Some((img, shape)) = self.cache.get_shaped(f.key, px(w), px(h), place) {
            mark = place.and_then(|p| corners(p, shape, (w, h), true));
            ui.set_photo(img);
        }
        let [fx, fy, fw, fh] = mark.unwrap_or_default();
        ui.set_photo_marked(mark.is_some());
        ui.set_photo_fx(fx);
        ui.set_photo_fy(fy);
        ui.set_photo_fw(fw);
        ui.set_photo_fh(fh);
        let root = self.lib.roots().unwrap_or_default().into_iter().find(|r| r.id == f.root);
        let folder = self.lib.full_path(&f).ok().and_then(|p| p.parent().map(|p| p.display().to_string())).unwrap_or_default();
        let drive = match &root {
            Some(r) if r.online => format!("{} · connected", r.path.display()),
            Some(r) => format!("{} · not connected", r.path.display()),
            None => String::new(),
        };
        let mut facts = vec![
            ("Folder", folder),
            ("Date", date_time(f.taken_at)),
            ("Date from", date_source(f.date_source).to_string()),
            ("Size", size_text(f.size)),
            ("Drive", drive),
        ];
        if !note(&f).is_empty() {
            facts.push(("State", note(&f).to_string()));
        }
        ui.set_photo_name(f.name.clone().into());
        let facts: Vec<Fact> = facts.into_iter().map(|(l, v)| Fact { label: l.into(), value: v.into() }).collect();
        ui.set_photo_facts(ModelRc::new(VecModel::from(facts)));
    }
}

/// The quiet line at the bottom of the library.
pub fn scan_line(p: &Progress) -> String {
    if let Some(e) = &p.error {
        return e.clone();
    }
    let offline = p.roots.iter().filter(|r| !r.online).count();
    let drives = match offline {
        0 => String::new(),
        1 => " · 1 drive not connected".into(),
        n => format!(" · {n} drives not connected"),
    };
    let step = match p.step {
        Step::Idle if p.total_photos == 0 => String::new(),
        Step::Idle => format!("{} · all checked", plural(p.total_photos, "photo", "photos")),
        Step::Listing => format!("Listing files: {} found", count_text(p.listed)),
        Step::Dates => format!("Reading dates: {} done", count_text(p.dated)),
        Step::Faces => format!("Faces: {} of {} photos", count_text(p.faces_done), count_text(p.faces_total)),
        Step::Previews => format!(
            "Checking photos {} of {}, {:.0} a second",
            count_text(p.previewed + p.failed),
            count_text(p.total_photos),
            p.per_second
        ),
    };
    let drives = if p.faces_on && p.faces_fault.is_some() { format!("{drives} · Faces cannot be found right now") } else { drives };
    let paused = if p.paused { " · Paused" } else { "" };
    format!("{step}{drives}{paused}")
}

/// The scan details panel, as label and value.
pub fn details(p: &Progress, memory: Option<u64>) -> Vec<(String, String)> {
    let share = (p.checked_share(None) * 100.0).floor();
    let mut out = vec![
        ("Listing".to_string(), format!("{} files found", count_text(p.listed))),
        ("Dates".to_string(), format!("{} read inside files", count_text(p.dated))),
        ("Previews".to_string(), format!("{} of {} ({share}%)", count_text(p.previewed), count_text(p.total_photos))),
        ("Speed".to_string(), format!("{:.0} photos a second", p.per_second)),
        ("Could not be read".to_string(), count_text(p.failed)),
        ("Photos checked for faces".to_string(), if p.faces_on { format!("{} of {}", count_text(p.faces_done), count_text(p.faces_total)) } else { "Turned off".into() }),
        ("Faces found".to_string(), count_text(p.faces_found)),
        ("Could not be checked for faces".to_string(), count_text(p.faces_failed)),
        ("Memory used".to_string(), memory.map_or("unknown".into(), size_text)),
    ];
    for r in &p.roots {
        let state = if r.online { "Connected" } else { "Not connected" };
        out.push((r.path.display().to_string(), state.to_string()));
    }
    out
}
