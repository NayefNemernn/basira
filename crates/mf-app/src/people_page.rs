//! The People page and the page of one person. The face desk reads and changes everything; this
//! shows its answers and passes on the user's corrections.

use crate::library_view::{plural, update, View, EDGE, END, ROW};
use crate::{App, FaceTile, HeadItem, PosterItem, RowItem, Words};
use mf_app::face_desk::{FaceAnswer, FaceAsk, FaceDesk, PersonPage, ScoredFile};
use mf_app::faces_view::{face_grid, match_rows, poster_grid, MatchRow};
use mf_core::people::{Edit, Person};
use mf_core::worker::Order;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Where the posters begin, and the height of a person's opening part. The same as in
/// people.slint.
const PEOPLE_TOP: f32 = 100.0;
const HERO: f64 = 300.0;
const HEAD: f64 = 52.0;
/// The buttons under a face to answer, with some space.
const ANSWERS: f64 = 64.0;
/// "Done. Undo" is shown this long.
const UNDO: Duration = Duration::from_secs(10);
/// While the scan runs, the page is read again at most this often.
const REFRESH: Duration = Duration::from_secs(5);

/// What the question on the screen is about.
enum Asking {
    AllCorrect { faces: Vec<i64>, person: i64 },
    SameName { person: i64, name: String, other: i64 },
    KeepName(Vec<Person>),
    /// Whether to find faces at all, and the photo to search for afterwards.
    FindFaces(Option<std::path::PathBuf>),
    DeleteFaces,
}

struct Open {
    id: i64,
    from: SharedString,
    page: Option<PersonPage>,
    rows: Vec<MatchRow>,
    unsure: Vec<ScoredFile>,
    scroll: f64,
    selecting: bool,
    /// Indexes into the page's files.
    chosen: HashSet<usize>,
}

pub struct People {
    desk: Rc<FaceDesk>,
    list: Option<Vec<Person>>,
    everyone: bool,
    selecting: bool,
    chosen: HashSet<i64>,
    scroll: f64,
    open: Option<Open>,
    /// The question whose answer fills the page, and corrections on their way.
    asked: u64,
    /// The accuracy report being written, or 0.
    report: u64,
    edits: HashSet<u64>,
    asking: Option<Asking>,
    undo_until: Option<Instant>,
    /// When the page was last read, and whether the scan has saved more since.
    read: Instant,
    stale: bool,
    /// What the scan's thread should do: after corrections, place loose faces and make portraits.
    orders: Vec<Order>,
    posters: Rc<VecModel<PosterItem>>,
    heads: Rc<VecModel<HeadItem>>,
    unsure: Rc<VecModel<FaceTile>>,
    faces: Rc<VecModel<FaceTile>>,
    rows: Rc<VecModel<RowItem>>,
}

impl People {
    pub fn new(ui: &App, desk: Rc<FaceDesk>) -> People {
        let p = People {
            desk,
            list: None,
            everyone: false,
            selecting: false,
            chosen: HashSet::new(),
            scroll: 0.0,
            open: None,
            asked: 0,
            edits: HashSet::new(),
            asking: None,
            undo_until: None,
            read: Instant::now(),
            stale: false,
            orders: Vec::new(),
            report: 0,
            posters: Rc::default(),
            heads: Rc::default(),
            unsure: Rc::default(),
            faces: Rc::default(),
            rows: Rc::default(),
        };
        ui.set_posters(ModelRc::from(p.posters.clone()));
        ui.set_person_heads(ModelRc::from(p.heads.clone()));
        ui.set_person_unsure(ModelRc::from(p.unsure.clone()));
        ui.set_person_faces(ModelRc::from(p.faces.clone()));
        ui.set_person_rows(ModelRc::from(p.rows.clone()));
        ui.set_question("".into());
        ui.set_undo_shown(false);
        p
    }

    /// Asks for the page again: the person's when one is open, else the list.
    fn read(&mut self) {
        self.asked = self.desk.ask(match &self.open {
            Some(o) => FaceAsk::Person(o.id),
            None => FaceAsk::People { everyone: self.everyone },
        });
        self.read = Instant::now();
        self.stale = false;
    }

    fn change(&mut self, ask: FaceAsk) {
        self.edits.insert(self.desk.ask(ask));
    }

    fn show(&mut self, id: i64, from: SharedString) {
        self.open = Some(Open {
            id,
            from,
            page: None,
            rows: Vec::new(),
            unsure: Vec::new(),
            scroll: 0.0,
            selecting: false,
            chosen: HashSet::new(),
        });
        self.read();
    }

    pub fn from(&self) -> SharedString {
        self.open.as_ref().map_or("people".into(), |o| o.from.clone())
    }

    pub fn close_person(&mut self) {
        self.open = None;
        self.read();
    }

    /// Orders for the scan since the last call.
    /// What Send sends on a person's page: the chosen photos while "Choose photos" is open,
    /// else every file the person is in.
    pub fn send_what(&self) -> Option<mf_core::chosen::What> {
        let o = self.open.as_ref()?;
        if o.selecting {
            let page = o.page.as_ref()?;
            let keys: Vec<i64> = o.chosen.iter().filter_map(|i| Some(page.files.get(*i)?.file.key)).collect();
            return (!keys.is_empty()).then_some(mf_core::chosen::What::Files(keys));
        }
        Some(mf_core::chosen::What::Person(o.id))
    }

    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    /// Still working on an answer. For the development script.
    pub fn busy(&self) -> bool {
        !self.edits.is_empty() || self.open.as_ref().is_some_and(|o| o.page.is_none()) || self.list.is_none() && self.open.is_none()
    }

    /// The scan saved something: the page may show less than there is now.
    pub fn saved_more(&mut self) {
        self.stale = true;
    }

    pub fn scroll(&self) -> f64 {
        self.scroll
    }

    pub fn person_scroll(&self) -> f64 {
        self.open.as_ref().map_or(0.0, |o| o.scroll)
    }

    pub fn row(&self, i: usize) -> Option<MatchRow> {
        self.open.as_ref()?.rows.get(i).cloned()
    }

    fn ask_user(&mut self, ui: &App, asking: Asking, text: String, answers: Vec<SharedString>) {
        self.asking = Some(asking);
        ui.set_question_answers(ModelRc::new(VecModel::from(answers)));
        ui.set_question(text.into());
    }

    /// Takes in the desk's answers. Returns whether the page changed.
    pub fn tick(&mut self, ui: &App, answers: &[(u64, FaceAnswer)]) -> bool {
        let mut changed = false;
        let words = ui.global::<Words>();
        for (n, answer) in answers {
            if *n == self.report && self.report != 0 {
                self.report = 0;
                ui.set_report_note(match answer {
                    FaceAnswer::Failed(why) => why.as_str().into(),
                    _ => words.get_report_saved(),
                });
            } else if self.edits.remove(n) {
                changed = true;
                match answer {
                    FaceAnswer::Edited(_) => {
                        self.undo_until = Some(Instant::now() + UNDO);
                        self.orders.push(Order::People);
                        self.read();
                    }
                    FaceAnswer::Undone | FaceAnswer::NothingToUndo => {
                        self.undo_until = None;
                        self.orders.push(Order::People);
                        self.read();
                    }
                    FaceAnswer::SameName { person, name, other } => {
                        let asking = Asking::SameName { person: *person, name: name.clone(), other: other.id };
                        let answers = vec![words.get_yes_join(), words.get_no_other(), words.get_cancel()];
                        self.ask_user(ui, asking, format!("Is this the same {}?", other.name), answers);
                    }
                    FaceAnswer::Failed(why) => ui.set_people_message(why.as_str().into()),
                    _ => {}
                }
            } else if *n == self.asked {
                changed = true;
                match answer {
                    FaceAnswer::People(list) => {
                        crate::measure::answered("People page");
                        self.chosen.retain(|c| list.iter().any(|p| p.id == *c));
                        self.list = Some(list.clone());
                    }
                    FaceAnswer::Person(page) => {
                        crate::measure::answered("One person");
                        if let Some(o) = self.open.as_mut().filter(|o| o.id == page.person.id) {
                            o.rows = match_rows(page.files.iter().map(|f| (f.file.clone(), f.place)).collect());
                            // Chosen files keep their marks when others arrive.
                            let marked: HashSet<i64> = o.chosen.iter().filter_map(|i| Some(o.page.as_ref()?.files.get(*i)?.file.key)).collect();
                            o.chosen = page.files.iter().enumerate().filter(|(_, f)| marked.contains(&f.file.key)).map(|(i, _)| i).collect();
                            o.page = Some(page.clone());
                        }
                    }
                    FaceAnswer::Unsure(person, faces) => {
                        if let Some(o) = self.open.as_mut().filter(|o| o.id == *person) {
                            o.unsure = faces.clone();
                        }
                    }
                    // Joined to someone else, or nobody is left in it.
                    FaceAnswer::NoSuchPerson if ui.get_page() == "person" => {
                        self.close_person();
                        ui.set_page("people".into());
                    }
                    FaceAnswer::Failed(why) => ui.set_people_message(why.as_str().into()),
                    _ => {}
                }
            }
        }
        if self.undo_until.is_some_and(|t| Instant::now() >= t) {
            self.undo_until = None;
        }
        ui.set_undo_shown(self.undo_until.is_some());
        let here = matches!(ui.get_page().as_str(), "people" | "person");
        if here && self.stale && self.edits.is_empty() && self.read.elapsed() >= REFRESH {
            self.read();
        }
        changed
    }
}

fn photos(n: u64) -> String {
    plural(n, "photo", "photos")
}

impl View {
    fn redraw(&mut self, ui: &App) {
        self.version += 1;
        self.draw(ui);
    }

    pub fn open_people(&mut self, ui: &App) {
        ui.set_panel("".into());
        ui.set_people_message("".into());
        self.people.open = None;
        self.people.read();
        ui.set_page("people".into());
        self.redraw(ui);
    }

    pub fn open_person(&mut self, ui: &App, id: i64) {
        let from = ui.get_page();
        ui.set_person_back(match from.as_str() { "people" => ui.global::<Words>().get_people(), _ => "Back to results".into() });
        ui.set_person_naming(false);
        ui.set_person_name("".into());
        ui.set_person_count("".into());
        ui.set_person_portrait(Image::default());
        self.people.show(id, from);
        ui.set_page("person".into());
        self.redraw(ui);
    }

    /// A poster: opens the person, or chooses them while several are being chosen.
    pub fn open_poster(&mut self, ui: &App, i: usize) {
        let p = &mut self.people;
        let Some(id) = p.list.as_ref().and_then(|l| l.get(i)).map(|p| p.id) else { return };
        if p.selecting {
            if !p.chosen.remove(&id) {
                p.chosen.insert(id);
            }
            self.redraw(ui);
        } else {
            self.open_person(ui, id);
        }
    }

    pub fn toggle_everyone(&mut self, ui: &App) {
        self.people.everyone = !self.people.everyone;
        self.people.scroll = 0.0;
        self.people.read();
        self.redraw(ui);
    }

    pub fn toggle_selecting(&mut self, ui: &App) {
        let p = &mut self.people;
        if ui.get_page() == "person" {
            if let Some(o) = &mut p.open {
                o.selecting = !o.selecting;
                o.chosen.clear();
                o.scroll = 0.0;
            }
        } else {
            p.selecting = !p.selecting;
            p.chosen.clear();
        }
        self.redraw(ui);
    }

    /// "These are the same person". Asks which name to keep if there are different ones.
    pub fn join_people(&mut self, ui: &App) {
        let p = &mut self.people;
        let Some(list) = &p.list else { return };
        // Most photos first, a named one before all others: that one is kept.
        let mut chosen: Vec<Person> = list.iter().filter(|x| p.chosen.contains(&x.id)).cloned().collect();
        chosen.sort_by_key(|x| (x.name.is_empty(), std::cmp::Reverse(x.photos)));
        if chosen.len() < 2 {
            return;
        }
        let mut names: Vec<Person> = Vec::new();
        for c in chosen.iter().filter(|c| !c.name.is_empty()) {
            if !names.iter().any(|n| n.name == c.name) {
                names.push(c.clone());
            }
        }
        if names.len() > 1 {
            let mut answers: Vec<SharedString> = names.iter().map(|n| n.name.as_str().into()).collect();
            answers.push(ui.global::<Words>().get_cancel());
            // The names first, in the order of the buttons.
            let rest: Vec<Person> = chosen.into_iter().filter(|c| !names.iter().any(|n| n.id == c.id)).collect();
            let count = names.len();
            names.extend(rest);
            p.ask_user(ui, Asking::KeepName(names), format!("They have {count} names. Which one should be kept?"), answers);
        } else {
            self.join(ui, chosen[0].id, chosen.iter().map(|c| c.id).collect());
        }
    }

    fn join(&mut self, ui: &App, keep: i64, all: Vec<i64>) {
        let others = all.into_iter().filter(|p| *p != keep).collect();
        self.people.change(FaceAsk::Edit(Edit::Merge { keep, others }));
        self.people.selecting = false;
        self.people.chosen.clear();
        self.redraw(ui);
    }

    pub fn name_person(&mut self, ui: &App, name: &str) {
        let Some(o) = &self.people.open else { return };
        let (id, name) = (o.id, name.trim().to_string());
        if o.page.as_ref().is_some_and(|p| p.person.name != name) {
            self.people.change(FaceAsk::Name(id, name));
        }
        self.redraw(ui);
    }

    /// "Yes" or "No" to a face under "Not sure". The next one moves up at once.
    pub fn answer_unsure(&mut self, ui: &App, i: usize, yes: bool) {
        let Some(o) = self.people.open.as_mut().filter(|o| i < o.unsure.len()) else { return };
        let (face, id) = (o.unsure.remove(i).face, o.id);
        self.people.change(FaceAsk::Edit(if yes { Edit::Same(vec![face], id) } else { Edit::NotThis(vec![face], id) }));
        self.redraw(ui);
    }

    /// Shows a face under "Not sure" in its whole photo.
    pub fn see_unsure(&mut self, ui: &App, i: usize) {
        let Some(f) = self.people.open.as_ref().and_then(|o| o.unsure.get(i)) else { return };
        if let Some(m) = match_rows(vec![(f.file.clone(), f.place)]).pop() {
            self.open_group(ui, m.row, Some(m.files));
            self.open_tile(ui, 0);
        }
    }

    pub fn choose_face(&mut self, ui: &App, i: usize) {
        if let Some(o) = &mut self.people.open {
            if !o.chosen.remove(&i) {
                o.chosen.insert(i);
            }
        }
        self.redraw(ui);
    }

    /// Takes the chosen photos' faces out of this person, or makes them a person of their own.
    pub fn move_chosen(&mut self, ui: &App, new_person: bool) {
        let Some(o) = &mut self.people.open else { return };
        let Some(page) = &o.page else { return };
        let faces: Vec<i64> = o.chosen.iter().filter_map(|i| page.files.get(*i)).flat_map(|f| f.faces.clone()).collect();
        if faces.is_empty() {
            return;
        }
        let id = o.id;
        o.chosen.clear();
        o.selecting = false;
        o.scroll = 0.0;
        self.people.change(FaceAsk::Edit(if new_person { Edit::NewPerson(faces) } else { Edit::NotThis(faces, id) }));
        self.redraw(ui);
    }

    pub fn all_correct(&mut self, ui: &App) {
        let Some(page) = self.people.open.as_ref().and_then(|o| o.page.as_ref()) else { return };
        let faces = page.files.iter().flat_map(|f| f.faces.clone()).collect();
        let text = format!("Confirm all {} as the same person?", photos(page.files.len() as u64));
        let asking = Asking::AllCorrect { faces, person: page.person.id };
        let words = ui.global::<Words>();
        self.people.ask_user(ui, asking, text, vec![words.get_confirm_all(), words.get_cancel()]);
    }

    pub fn question_answered(&mut self, ui: &App, i: usize) {
        ui.set_question("".into());
        match self.people.asking.take() {
            Some(Asking::AllCorrect { faces, person }) if i == 0 => self.people.change(FaceAsk::Edit(Edit::Same(faces, person))),
            Some(Asking::SameName { person, other, .. }) if i == 0 => {
                self.people.change(FaceAsk::Edit(Edit::Merge { keep: other, others: vec![person] }));
                // The page goes on as the person both now are.
                if let Some(o) = &mut self.people.open {
                    o.id = other;
                }
            }
            Some(Asking::SameName { person, name, .. }) if i == 1 => self.people.change(FaceAsk::Edit(Edit::Name(person, name))),
            Some(Asking::KeepName(people)) => {
                // The last button is Cancel, so its number is the number of names.
                let names = ui.get_question_answers().row_count().saturating_sub(1);
                if i < names {
                    self.join(ui, people[i].id, people.iter().map(|p| p.id).collect());
                }
            }
            Some(Asking::FindFaces(search)) => {
                self.set_faces(ui, i == 0);
                if let (0, Some(path)) = (i, search) {
                    self.search_photo(ui, path);
                }
            }
            Some(Asking::DeleteFaces) if i == 0 => self.forget_faces(ui),
            _ => {}
        }
        self.redraw(ui);
    }

    /// Asks whether faces should be found: once per library, and when a search needs it.
    pub(crate) fn ask_about_faces(&mut self, ui: &App, search: Option<std::path::PathBuf>) {
        let words = ui.global::<Words>();
        let answers = vec![words.get_find_faces(), words.get_not_now()];
        self.people.ask_user(ui, Asking::FindFaces(search), words.get_faces_question().into(), answers);
    }

    pub fn toggle_faces(&mut self, ui: &App) {
        self.set_faces(ui, !self.faces_on);
    }

    fn set_faces(&mut self, ui: &App, on: bool) {
        self.faces_on = on;
        self.faces_answered = true;
        ui.set_faces_on(on);
        self.show_faces_note(ui, "".into());
        self.people.orders.push(Order::Faces(on));
    }

    /// Trouble with the AI files is always said, before anything else.
    pub(crate) fn show_faces_note(&self, ui: &App, note: SharedString) {
        ui.set_faces_note(if self.ai_ready { note } else { ui.global::<Words>().get_faces_damaged() });
    }

    pub fn delete_faces(&mut self, ui: &App) {
        let words = ui.global::<Words>();
        let answers = vec![words.get_delete_yes(), words.get_cancel()];
        self.people.ask_user(ui, Asking::DeleteFaces, words.get_delete_question().into(), answers);
    }

    pub fn save_report(&mut self, ui: &App, path: std::path::PathBuf) {
        ui.set_report_note(ui.global::<Words>().get_saving_report());
        self.people.report = self.desk.ask(FaceAsk::Report(path));
    }

    /// Lets go of everything about faces in the window, and orders the rest deleted.
    fn forget_faces(&mut self, ui: &App) {
        self.desk.ask(FaceAsk::Forget);
        self.faces_on = false;
        self.faces_answered = true;
        ui.set_faces_on(false);
        self.faces.close(ui);
        self.cache.forget_faces();
        self.close_group();
        let p = &mut self.people;
        (p.list, p.open, p.undo_until, p.asked) = (None, None, None, 0);
        p.chosen.clear();
        p.edits.clear();
        for m in [&p.unsure, &p.faces] {
            update(m, Vec::new());
        }
        update(&p.posters, Vec::new());
        ui.set_person_portrait(Image::default());
        ui.set_person_name("".into());
        p.orders.push(Order::DeleteFaces);
        self.show_faces_note(ui, ui.global::<Words>().get_deleting());
        ui.set_page("library".into());
    }

    pub fn undo(&mut self, ui: &App) {
        self.people.undo_until = None;
        self.people.change(FaceAsk::Undo);
        self.redraw(ui);
    }

    pub(crate) fn scroll_people(&mut self, by: f64, w: f32, h: f32) {
        let height = poster_grid(self.people.list.as_ref().map_or(0, Vec::len), w - 2.0 * EDGE).height();
        let most = (height + 30.0 - (h - PEOPLE_TOP) as f64).max(0.0);
        self.people.scroll = (self.people.scroll + by).clamp(0.0, most);
    }

    pub(crate) fn scroll_person(&mut self, by: f64, w: f32, h: f32) {
        let Some(o) = &mut self.people.open else { return };
        let count = o.page.as_ref().map_or(0, |p| p.files.len());
        let height = if o.selecting {
            face_grid(count, w - 2.0 * EDGE).height()
        } else {
            unsure_height(o, w) + o.rows.len() as f64 * ROW
        };
        o.scroll = (o.scroll + by).clamp(0.0, (HERO + height + END - h as f64).max(0.0));
    }

    pub(crate) fn draw_people(&mut self, ui: &App, w: f32, h: f32, px: &dyn Fn(f32) -> u32) {
        self.scroll_people(0.0, w, h);
        let words = ui.global::<Words>();
        let p = &self.people;
        ui.set_people_everyone(p.everyone);
        ui.set_people_selecting(p.selecting);
        ui.set_people_chosen(p.chosen.len() as i32);
        let list = p.list.as_deref().unwrap_or_default();
        if p.list.is_some() {
            let message = if !list.is_empty() { "".into() } else if !self.faces_on { words.get_faces_off() } else if p.everyone { words.get_no_faces() } else { words.get_no_people() };
            ui.set_people_message(message);
        }
        let mut items = Vec::new();
        for (i, [x, y, w, h]) in poster_grid(list.len(), w - 2.0 * EDGE).visible(p.scroll, h - PEOPLE_TOP) {
            let person = &list[i];
            let picture = self.cache.get_person(person.id, person.cover_face.unwrap_or(0), px(w), px(h)).unwrap_or_default();
            items.push(poster(ui, i, person, [x, y, w, h], picture, p.chosen.contains(&person.id)));
        }
        update(&p.posters, items);
    }

    /// The people whose names match, above the files found.
    pub(crate) fn found_people(&mut self, ui: &App, people: &[Person], y: f64, w: f32, px: &dyn Fn(f32) -> u32) -> Vec<PosterItem> {
        let fits = ((w - 2.0 * EDGE) / 240.0).floor().max(1.0) as usize;
        let mut items = Vec::new();
        for (i, person) in people.iter().take(fits).enumerate() {
            let picture = self.cache.get_person(person.id, person.cover_face.unwrap_or(0), px(69.0), px(92.0)).unwrap_or_default();
            items.push(poster(ui, i, person, [EDGE + i as f32 * 240.0, y as f32, 230.0, 92.0], picture, false));
        }
        items
    }

    pub(crate) fn draw_person(&mut self, ui: &App, w: f32, h: f32, px: &dyn Fn(f32) -> u32) {
        self.scroll_person(0.0, w, h);
        let p = &self.people;
        let Some(o) = &p.open else { return };
        ui.set_person_hero_y(-o.scroll.min(10_000.0) as f32);
        ui.set_person_selecting(o.selecting);
        ui.set_person_chosen(o.chosen.len() as i32);
        let Some(page) = &o.page else {
            for m in [&p.unsure, &p.faces] {
                update(m, Vec::new());
            }
            update(&p.heads, Vec::new());
            update(&p.rows, Vec::new());
            return;
        };
        let person = &page.person;
        if let Some(img) = self.cache.get_person(person.id, person.cover_face.unwrap_or(0), px(204.0), px(272.0)) {
            ui.set_person_portrait(img);
        }
        // Not while the user is typing a new one.
        if !ui.get_person_naming() {
            ui.set_person_name(person.name.as_str().into());
        }
        ui.set_person_count(photos(page.files.len() as u64).into());
        ui.set_person_can_confirm(page.files.iter().any(|f| !f.sure));

        let mut heads = Vec::new();
        let mut unsure = Vec::new();
        let mut faces = Vec::new();
        let mut wanted = Vec::new();
        let top = HERO - o.scroll;
        if o.selecting {
            for (i, [x, y, w, side]) in face_grid(page.files.len(), w - 2.0 * EDGE).visible(-top, h) {
                let f = &page.files[i];
                let picture = self.cache.get_face(f.file.key, f.place, px(w), px(side), false).unwrap_or_default();
                faces.push(FaceTile { index: i as i32, x: x + EDGE, y, w, h: side, picture, chosen: o.chosen.contains(&i) });
            }
        } else {
            let tall = unsure_height(o, w);
            if tall > 0.0 && top + tall > 0.0 {
                let note = format!("{} that may be this person", photos(o.unsure.len() as u64));
                heads.push(HeadItem { y: top as f32, text: ui.global::<Words>().get_not_sure(), note: note.into() });
                // One line of them: answering one brings the next.
                for (i, [x, y, w, side]) in face_grid(o.unsure.len(), w - 2.0 * EDGE).visible(0.0, 1.0) {
                    let f = &o.unsure[i];
                    let picture = self.cache.get_face(f.file.key, f.place, px(w), px(side), true).unwrap_or_default();
                    let y = y + (top + HEAD) as f32;
                    unsure.push(FaceTile { index: i as i32, x: x + EDGE, y, w, h: side, picture, chosen: false });
                }
            }
            for (i, m) in o.rows.iter().enumerate() {
                let y = top + tall + i as f64 * ROW;
                if y > -ROW && y < h as f64 {
                    wanted.push((i, m.clone(), y));
                }
            }
        }
        update(&p.heads, heads);
        update(&p.unsure, unsure);
        update(&p.faces, faces);
        let rows = wanted.into_iter().map(|(i, m, y)| self.strip(i, &m.row, &m.files, y, w, px)).collect();
        update(&self.people.rows, rows);
    }

    /// The months the open person is in, newest first.
    pub(crate) fn person_months(&self) -> Vec<i64> {
        self.people.open.iter().flat_map(|o| o.rows.iter().map(|m| m.row.month)).collect()
    }
}

fn unsure_height(o: &Open, w: f32) -> f64 {
    let line = face_grid(o.unsure.len().min(1), w - 2.0 * EDGE).height();
    if o.unsure.is_empty() { 0.0 } else { HEAD + line + ANSWERS }
}

fn poster(ui: &App, i: usize, p: &Person, [x, y, w, h]: [f32; 4], picture: Image, chosen: bool) -> PosterItem {
    let name = if p.name.is_empty() { ui.global::<Words>().get_add_name() } else { p.name.as_str().into() };
    PosterItem { index: i as i32, x, y, w, h, picture, name, named: !p.name.is_empty(), count: photos(p.photos).into(), chosen }
}
