//! Faces found in photos and the people they belong to, inside the encrypted library.

use crate::faces::DIM;
use crate::grouping::Levels;
use crate::helper::FoundFace;
use crate::library::{file_row, kind_code, state_code, FileRow, Kind, Library, State, ROW_COLUMNS};
use rusqlite::{params, OptionalExtension, Result, Row, Transaction};

/// Unnamed people are shown on the People page once they are in this many photos.
pub const SHOWN_FROM: i64 = 3;

pub(crate) const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS faces (
        id INTEGER PRIMARY KEY AUTOINCREMENT, file INTEGER NOT NULL,
        x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
        score REAL NOT NULL, print BLOB NOT NULL, cell INTEGER,
        person INTEGER, sure INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS faces_file ON faces (file);
    CREATE INDEX IF NOT EXISTS faces_person ON faces (person, file);
    CREATE INDEX IF NOT EXISTS faces_cell ON faces (cell);
    CREATE TABLE IF NOT EXISTS face_checks (
        file INTEGER PRIMARY KEY, content INTEGER, faces INTEGER NOT NULL, fault TEXT);
    CREATE TABLE IF NOT EXISTS people (
        id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL DEFAULT '',
        cover_face INTEGER, picture BLOB);
    CREATE TABLE IF NOT EXISTS not_person (
        face INTEGER NOT NULL, person INTEGER NOT NULL, PRIMARY KEY (face, person)) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS not_person_person ON not_person (person);
    CREATE TABLE IF NOT EXISTS face_cells (cell INTEGER PRIMARY KEY, centre BLOB NOT NULL);
    CREATE TABLE IF NOT EXISTS facts (name TEXT PRIMARY KEY, value) WITHOUT ROWID;";

/// Which matcher made the fingerprints in this library.
const MATCHER: &str = "matcher";
/// Photos whose faces wait for new fingerprints.
pub(crate) const PRINT_AGAIN: &str = "print again";
const REGROUP: &str = "regroup after new prints";
const STRONG: &str = "strong level";
const POSSIBLE: &str = "possible level";
/// A face found again shares at least this much of its box with the one saved before.
const SAME_FACE_AGAIN: f32 = 0.5;

fn box_overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / (a[2] * a[3] + b[2] * b[3] - w * h)
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredFace {
    pub id: i64,
    pub file: i64,
    /// x, y, width and height as shares of the upright picture.
    pub place: [f32; 4],
    pub score: f32,
    pub person: Option<i64>,
    /// The user said so, so nothing automatic may change it.
    pub sure: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: i64,
    /// Empty until the user gives one.
    pub name: String,
    pub photos: u64,
    pub cover_face: Option<i64>,
    pub has_picture: bool,
}

/// A correction by the user. The numbers in the lists are face ids unless said otherwise.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Gives a person a name. An empty one takes it away.
    Name(i64, String),
    /// These faces are this person.
    Same(Vec<i64>, i64),
    /// These faces are not this person.
    NotThis(Vec<i64>, i64),
    /// These faces are a person of their own.
    NewPerson(Vec<i64>),
    /// These people are all the person `keep`.
    Merge { keep: i64, others: Vec<i64> },
}

/// How everything a correction touches was before it, for Undo. Kept in memory only.
#[derive(Clone, Default)]
pub struct Snapshot {
    /// Face, person, sure.
    faces: Vec<(i64, Option<i64>, bool)>,
    rejected: Vec<(i64, i64)>,
    /// The people whose rejections are held in full, whether or not they had any.
    of: Vec<i64>,
    /// Id, name, cover face, picture.
    people: Vec<(i64, String, Option<i64>, Option<Vec<u8>>)>,
}

fn snapshot(tx: &Transaction, edit: &Edit) -> Result<Snapshot> {
    let mut s = Snapshot::default();
    let mut faces: Vec<i64> = Vec::new();
    match edit {
        Edit::Name(person, _) => s.of.push(*person),
        Edit::Same(f, person) | Edit::NotThis(f, person) => {
            faces.extend(f);
            s.of.push(*person);
        }
        Edit::NewPerson(f) => faces.extend(f),
        Edit::Merge { keep, others } => {
            s.of.push(*keep);
            s.of.extend(others);
            for p in &s.of {
                let of: Vec<i64> = tx.prepare_cached("SELECT id FROM faces WHERE person = ?")?.query_map([p], |r| r.get(0))?.collect::<Result<_>>()?;
                faces.extend(of);
            }
        }
    }
    let mut rejected = std::collections::BTreeSet::new();
    for f in &faces {
        let was = tx
            .prepare_cached("SELECT person, sure FROM faces WHERE id = ?")?
            .query_row([f], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get(1)?)))
            .optional()?;
        let Some((person, sure)) = was else { continue };
        // A person who loses the last face goes, with everything known about them.
        s.of.extend(person);
        s.faces.push((*f, person, sure));
        for p in tx.prepare_cached("SELECT person FROM not_person WHERE face = ?")?.query_map([f], |r| r.get(0))? {
            rejected.insert((*f, p?));
        }
    }
    s.of.sort_unstable();
    s.of.dedup();
    for p in &s.of {
        for f in tx.prepare_cached("SELECT face FROM not_person WHERE person = ?")?.query_map([p], |r| r.get(0))? {
            rejected.insert((f?, *p));
        }
        let person = tx
            .prepare_cached("SELECT id, name, cover_face, picture FROM people WHERE id = ?")?
            .query_row([p], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        s.people.extend(person);
    }
    s.rejected = rejected.into_iter().collect();
    Ok(s)
}

const FACE_COLUMNS: &str = "id, file, x, y, w, h, score, person, sure";

/// A name as it is compared: one spelling, small letters, single spaces.
fn simple(name: &str) -> String {
    crate::library::normalise(name).to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn face_row(r: &Row) -> Result<StoredFace> {
    Ok(StoredFace {
        id: r.get(0)?,
        file: r.get(1)?,
        place: [r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?],
        score: r.get(6)?,
        person: r.get(7)?,
        sure: r.get(8)?,
    })
}

/// Forgets a file's faces because the file changed or went. Returns whether it had any, in
/// which case `tidy` must run before the transaction ends.
pub(crate) fn forget_file(tx: &Transaction, file: i64) -> Result<bool> {
    tx.prepare_cached("DELETE FROM face_checks WHERE file = ?")?.execute([file])?;
    tx.prepare_cached("DELETE FROM not_person WHERE face IN (SELECT id FROM faces WHERE file = ?)")?.execute([file])?;
    Ok(tx.prepare_cached("DELETE FROM faces WHERE file = ?")?.execute([file])? > 0)
}

/// Asks for a photo to be compared with what its faces were found in.
pub(crate) fn look_again(tx: &Transaction, file: i64) -> Result<()> {
    // Without a content hash there is nothing to compare.
    // A photo waiting for new fingerprints is looked at anyway, and keeps its faces by place.
    tx.prepare_cached("UPDATE face_checks SET fault = 'look again' WHERE file = ? AND content IS NOT NULL AND fault IS NOT 'print again'")?.execute([file])?;
    tx.prepare_cached("DELETE FROM face_checks WHERE file = ? AND content IS NULL AND fault IS NOT 'print again'")?.execute([file])?;
    Ok(())
}

/// Removes unnamed people without faces, and portraits of faces that are no longer that person.
pub(crate) fn tidy(tx: &Transaction) -> Result<()> {
    tx.execute("DELETE FROM people WHERE name = '' AND NOT EXISTS (SELECT 1 FROM faces WHERE person = people.id)", [])?;
    tx.execute("DELETE FROM not_person WHERE person NOT IN (SELECT id FROM people)", [])?;
    tx.execute(
        "UPDATE people SET cover_face = NULL, picture = NULL WHERE cover_face IS NOT NULL
         AND NOT EXISTS (SELECT 1 FROM faces WHERE id = people.cover_face AND person = people.id)",
        [],
    )?;
    Ok(())
}

fn apply(tx: &Transaction, edit: &Edit) -> Result<Option<i64>> {
    let mut made = None;
    match edit {
        Edit::Name(person, name) => {
            tx.execute("UPDATE people SET name = ? WHERE id = ?", params![name.trim(), person])?;
        }
        Edit::Same(faces, person) => {
            for f in faces {
                tx.prepare_cached("DELETE FROM not_person WHERE face = ? AND person = ?")?.execute([f, person])?;
                tx.prepare_cached("UPDATE faces SET person = ?, sure = 1 WHERE id = ?")?.execute([person, f])?;
            }
        }
        Edit::NotThis(faces, person) => {
            for f in faces {
                tx.prepare_cached("INSERT OR IGNORE INTO not_person SELECT id, ?2 FROM faces WHERE id = ?1")?.execute([f, person])?;
                tx.prepare_cached("UPDATE faces SET person = NULL, sure = 0 WHERE id = ? AND person = ?")?.execute([f, person])?;
            }
        }
        Edit::NewPerson(faces) => {
            tx.execute("INSERT INTO people DEFAULT VALUES", [])?;
            let person = tx.last_insert_rowid();
            for f in faces {
                // Taken out of another person: never to be put back there.
                tx.prepare_cached("INSERT OR IGNORE INTO not_person SELECT id, person FROM faces WHERE id = ? AND person IS NOT NULL")?
                    .execute([f])?;
                tx.prepare_cached("UPDATE faces SET person = ?, sure = 1 WHERE id = ?")?.execute([person, *f])?;
            }
            made = Some(person);
        }
        Edit::Merge { keep, others } => {
            for other in others.iter().filter(|o| *o != keep) {
                tx.execute(
                    "UPDATE people SET name = coalesce((SELECT name FROM people WHERE id = ?2), '') WHERE id = ?1 AND name = ''",
                    [keep, other],
                )?;
                tx.execute("UPDATE faces SET person = ?1, sure = 1 WHERE person = ?2", [keep, other])?;
                tx.execute("INSERT OR IGNORE INTO not_person SELECT face, ?1 FROM not_person WHERE person = ?2", [keep, other])?;
                tx.execute("DELETE FROM people WHERE id = ?", [other])?;
            }
            // Someone once kept apart from one of them has now been joined on purpose.
            tx.execute("DELETE FROM not_person WHERE person = ?1 AND face IN (SELECT id FROM faces WHERE person = ?1)", [keep])?;
        }
    }
    tidy(tx)?;
    Ok(made)
}

fn person_row(r: &rusqlite::Row) -> Result<Person> {
    Ok(Person { id: r.get(0)?, name: r.get(1)?, photos: r.get::<_, i64>(2)? as u64, cover_face: r.get(3)?, has_picture: r.get(4)? })
}

impl Library {
    /// Whether the user wants faces to be found.
    pub fn faces_on(&self) -> Result<bool> {
        Ok(self.fact("faces")?.unwrap_or(0) == 1)
    }

    pub fn set_faces_on(&mut self, on: bool) -> Result<()> {
        self.set_fact("faces", on.into())
    }

    /// Whether the user has answered the question about finding faces.
    pub fn faces_answered(&self) -> Result<bool> {
        Ok(self.fact("faces")?.is_some())
    }

    pub(crate) fn fact(&self, name: &str) -> Result<Option<i64>> {
        self.connection().prepare_cached("SELECT value FROM facts WHERE name = ?")?.query_row([name], |r| r.get(0)).optional()
    }

    pub(crate) fn set_fact(&mut self, name: &str, value: i64) -> Result<()> {
        self.connection().execute("INSERT OR REPLACE INTO facts (name, value) VALUES (?, ?)", params![name, value])?;
        Ok(())
    }

    /// Starts using another matcher: every photo with faces is asked for again, to give its
    /// faces new fingerprints while keeping who they are. Returns how many photos that is.
    pub fn start_matcher(&mut self, matcher: i64) -> Result<usize> {
        // Libraries from before matchers were counted have SFace's fingerprints.
        if self.fact(MATCHER)?.unwrap_or(1) == matcher {
            return Ok(0);
        }
        let tx = self.transaction()?;
        let n = tx.execute(
            "UPDATE face_checks SET fault = ?1 WHERE faces > 0 AND (fault IS NULL OR fault = 'look again')",
            [PRINT_AGAIN],
        )?;
        // Cells and groups were made from the old fingerprints.
        tx.execute("UPDATE faces SET cell = NULL", [])?;
        tx.execute("DELETE FROM face_cells", [])?;
        tx.execute("INSERT OR REPLACE INTO facts (name, value) VALUES (?, ?)", params![MATCHER, matcher])?;
        // Levels tuned for the old fingerprints mean nothing for the new ones.
        tx.execute("DELETE FROM facts WHERE name IN (?, ?)", [STRONG, POSSIBLE])?;
        if n > 0 {
            tx.execute("INSERT OR REPLACE INTO facts (name, value) VALUES (?, 1)", [REGROUP])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// The match levels tuned for this library, or the matcher's own.
    pub fn levels(&self) -> Result<Levels> {
        Ok(match (self.fact(STRONG)?, self.fact(POSSIBLE)?) {
            (Some(s), Some(p)) => Levels { strong: s as f32 / 10_000.0, possible: p as f32 / 10_000.0 },
            _ => Levels::DEFAULT,
        })
    }

    pub fn set_levels(&mut self, levels: &Levels) -> Result<()> {
        let tx = self.transaction()?;
        for (name, level) in [(STRONG, levels.strong), (POSSIBLE, levels.possible)] {
            tx.execute("INSERT OR REPLACE INTO facts (name, value) VALUES (?, ?)", params![name, (level * 10_000.0).round() as i64])?;
        }
        tx.commit()
    }

    /// Faces the user has confirmed.
    pub fn confirmed_count(&self) -> Result<u64> {
        self.connection().query_row("SELECT count(*) FROM faces WHERE sure = 1", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
    }

    /// Whether any photo the scan can reach waits for new fingerprints.
    pub fn printing_any(&self) -> Result<bool> {
        // Only photos the scan can reach: an unplugged drive must not hold everything up.
        Ok(self
            .connection()
            .prepare_cached(
                "SELECT 1 FROM face_checks c JOIN files f ON f.key = c.file JOIN roots r ON r.id = f.root
                 WHERE c.fault = ?1 AND r.online AND f.state = ?2 LIMIT 1",
            )?
            .query_row(params![PRINT_AGAIN, state_code(State::Ok)], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// Whether this photo's faces wait for new fingerprints.
    pub fn printing_again(&self, file: i64) -> Result<bool> {
        Ok(self
            .connection()
            .prepare_cached("SELECT 1 FROM face_checks WHERE file = ? AND fault = ?")?
            .query_row(params![file, PRINT_AGAIN], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// Gives a photo's faces their new fingerprints. A face is the found face whose box shares
    /// most with it; it keeps its id and person. A face not found again is dropped, a new one is
    /// added. Returns every face of the photo with its new fingerprint.
    pub fn print_again(&mut self, file: i64, found: &[FoundFace]) -> Result<Vec<(i64, [i8; DIM])>> {
        let tx = self.transaction()?;
        let had: Vec<(i64, [f32; 4])> = tx
            .prepare_cached("SELECT id, x, y, w, h FROM faces WHERE file = ? ORDER BY id")?
            .query_map([file], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])))?
            .collect::<Result<_>>()?;
        let mut used = vec![false; had.len()];
        let mut printed = Vec::with_capacity(found.len());
        for f in found {
            let place = [f.face.x, f.face.y, f.face.w, f.face.h];
            let print: Vec<u8> = f.print.iter().map(|x| *x as u8).collect();
            let best = had
                .iter()
                .enumerate()
                .filter(|(i, _)| !used[*i])
                .map(|(i, h)| (i, box_overlap(h.1, place)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let id = match best {
                Some((i, o)) if o >= SAME_FACE_AGAIN => {
                    used[i] = true;
                    tx.prepare_cached("UPDATE faces SET x = ?, y = ?, w = ?, h = ?, score = ?, print = ? WHERE id = ?")?
                        .execute(params![f.face.x, f.face.y, f.face.w, f.face.h, f.face.score, print, had[i].0])?;
                    had[i].0
                }
                _ => {
                    tx.prepare_cached("INSERT INTO faces (file, x, y, w, h, score, print) VALUES (?, ?, ?, ?, ?, ?, ?)")?
                        .execute(params![file, f.face.x, f.face.y, f.face.w, f.face.h, f.face.score, print])?;
                    tx.last_insert_rowid()
                }
            };
            printed.push((id, f.print));
        }
        let lost: Vec<i64> = had.iter().zip(&used).filter(|(_, u)| !**u).map(|(h, _)| h.0).collect();
        for id in &lost {
            tx.prepare_cached("DELETE FROM not_person WHERE face = ?")?.execute([id])?;
            tx.prepare_cached("DELETE FROM faces WHERE id = ?")?.execute([id])?;
        }
        tx.prepare_cached("UPDATE face_checks SET fault = NULL, faces = ? WHERE file = ?")?.execute(params![found.len() as i64, file])?;
        // Their unsure faces were grouped by the old fingerprints: grouped again once all are done.
        tx.execute("INSERT OR REPLACE INTO facts (name, value) VALUES (?, 1)", [REGROUP])?;
        if !lost.is_empty() {
            tidy(&tx)?;
        }
        tx.commit()?;
        Ok(printed)
    }

    /// Whether the unsure faces wait to be grouped again with new fingerprints, and none waits
    /// for its fingerprint any more.
    pub fn regroup_due(&self) -> Result<bool> {
        Ok(!self.printing_any()? && self.fact(REGROUP)?.unwrap_or(0) == 1)
    }

    pub fn regrouped(&mut self) -> Result<()> {
        self.set_fact(REGROUP, 0)
    }

    /// Photos on connected drives not looked at for faces yet, newest first.
    pub fn needs_faces(&self, limit: usize) -> Result<Vec<FileRow>> {
        self.connection()
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 LEFT JOIN face_checks c ON c.file = f.key
                 WHERE f.kind = ?1 AND f.state = ?2 AND r.online AND (c.file IS NULL OR c.fault IN ('look again', 'print again'))
                 ORDER BY f.order_id DESC LIMIT ?3"
            ))?
            .query_map(params![kind_code(Kind::Photo), state_code(State::Ok), limit as i64], file_row)?
            .collect()
    }

    /// Like `needs_faces`, but only in one folder of one added location and the folders inside it.
    pub fn needs_faces_in(&self, root: i64, folder: &str, limit: usize) -> Result<Vec<FileRow>> {
        self.connection()
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 LEFT JOIN face_checks c ON c.file = f.key
                 WHERE f.root = ?1 AND (f.folder = ?2 OR substr(f.folder, 1, length(?2) + 1) = ?2 || '/')
                 AND f.kind = ?3 AND f.state = ?4 AND r.online AND (c.file IS NULL OR c.fault IN ('look again', 'print again'))
                 ORDER BY f.order_id DESC LIMIT ?5"
            ))?
            .query_map(params![root, folder, kind_code(Kind::Photo), state_code(State::Ok), limit as i64], file_row)?
            .collect()
    }

    /// Saves the faces of one photo, replacing any it had, and marks it as looked at. Returns
    /// their ids in the same order. `content` is the file's content hash, used to find it again
    /// if it is moved.
    pub fn put_faces(&mut self, file: i64, content: Option<i64>, faces: &[FoundFace]) -> Result<Vec<i64>> {
        let tx = self.transaction()?;
        let had = forget_file(&tx, file)?;
        let mut ids = Vec::with_capacity(faces.len());
        for f in faces {
            let print: Vec<u8> = f.print.iter().map(|x| *x as u8).collect();
            tx.prepare_cached("INSERT INTO faces (file, x, y, w, h, score, print) VALUES (?, ?, ?, ?, ?, ?, ?)")?
                .execute(params![file, f.face.x, f.face.y, f.face.w, f.face.h, f.face.score, print])?;
            ids.push(tx.last_insert_rowid());
        }
        tx.prepare_cached("INSERT INTO face_checks (file, content, faces) VALUES (?, ?, ?)")?
            .execute(params![file, content, faces.len() as i64])?;
        if had {
            tidy(&tx)?;
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Marks a photo whose faces could not be looked for, so it is not tried again.
    pub fn fail_faces(&mut self, file: i64, fault: &str) -> Result<()> {
        let tx = self.transaction()?;
        // Faces still holding the old matcher's fingerprints cannot be compared with any other.
        let waiting = tx
            .prepare_cached("SELECT 1 FROM face_checks WHERE file = ? AND fault = ?")?
            .query_row(params![file, PRINT_AGAIN], |_| Ok(()))
            .optional()?
            .is_some();
        if waiting && forget_file(&tx, file)? {
            tidy(&tx)?;
        }
        tx.execute("INSERT OR REPLACE INTO face_checks (file, faces, fault) VALUES (?, 0, ?)", params![file, fault])?;
        tx.commit()
    }

    /// The content hash the photo had when its faces were found.
    pub(crate) fn face_content(&self, file: i64) -> Result<Option<i64>> {
        self.connection()
            .prepare_cached("SELECT content FROM face_checks WHERE file = ?")?
            .query_row([file], |r| r.get(0))
            .optional()
            .map(Option::flatten)
    }

    /// The photo is the same as before, so its faces still hold.
    pub(crate) fn still_the_same(&mut self, file: i64) -> Result<()> {
        self.connection().execute("UPDATE face_checks SET fault = NULL WHERE file = ? AND fault IS NOT 'print again'", [file])?;
        Ok(())
    }

    /// Parts files into those whose faces are known with a content hash, and the others.
    pub(crate) fn split_checked(&self, keys: Vec<i64>) -> Result<(Vec<i64>, Vec<i64>)> {
        let mut known = Vec::new();
        let mut others = Vec::new();
        for key in keys {
            if self.face_content(key)?.is_some() { known.push(key) } else { others.push(key) }
        }
        Ok((known, others))
    }

    /// Key, size and content hash of files whose faces are known.
    pub(crate) fn contents_of(&self, keys: &[i64]) -> Result<Vec<(i64, i64, i64)>> {
        let mut find = self.connection().prepare_cached(
            "SELECT f.size, c.content FROM files f JOIN face_checks c ON c.file = f.key WHERE f.key = ? AND c.content IS NOT NULL",
        )?;
        let mut found = Vec::new();
        for key in keys {
            found.extend(find.query_row([key], |r| Ok((*key, r.get(0)?, r.get(1)?))).optional()?);
        }
        Ok(found)
    }

    /// Photos not looked at for faces yet that have one of these sizes.
    pub(crate) fn unchecked_by_size(&self, sizes: &std::collections::HashSet<i64>) -> Result<std::collections::HashMap<i64, Vec<i64>>> {
        let mut by_size: std::collections::HashMap<i64, Vec<i64>> = Default::default();
        let mut find = self.connection().prepare_cached(
            "SELECT f.key, f.size FROM files f JOIN roots r ON r.id = f.root LEFT JOIN face_checks c ON c.file = f.key
             WHERE f.kind = ?1 AND f.state = ?2 AND r.online AND c.file IS NULL",
        )?;
        let mut rows = find.query(params![kind_code(Kind::Photo), state_code(State::Ok)])?;
        while let Some(r) = rows.next()? {
            let size = r.get(1)?;
            if sizes.contains(&size) {
                by_size.entry(size).or_default().push(r.get(0)?);
            }
        }
        Ok(by_size)
    }

    /// Gives one file's faces and preview to another, which is the same photo in a new place.
    pub fn take_over(&mut self, old: i64, new: i64) -> Result<()> {
        let tx = self.transaction()?;
        tx.execute("UPDATE faces SET file = ?2 WHERE file = ?1", [old, new])?;
        tx.execute("UPDATE OR REPLACE face_checks SET file = ?2 WHERE file = ?1", [old, new])?;
        tx.execute("UPDATE OR IGNORE previews SET key = ?2 WHERE key = ?1", [old, new])?;
        tx.commit()
    }

    /// Faces without a person. After a finished scan there are none.
    pub fn unplaced_faces(&self) -> Result<u64> {
        self.connection().query_row("SELECT count(*) FROM faces WHERE person IS NULL", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
    }

    pub fn person_picture(&self, person: i64) -> Result<Option<Vec<u8>>> {
        self.connection()
            .prepare_cached("SELECT picture FROM people WHERE id = ?")?
            .query_row([person], |r| r.get(0))
            .optional()
            .map(Option::flatten)
    }

    /// People on the People page who have no picture, each with the face that shows them best:
    /// (person, face, file, place). Only files that can be opened now.
    pub(crate) fn needs_picture(&self, limit: usize) -> Result<Vec<(i64, i64, FileRow, [f32; 4])>> {
        let people: Vec<i64> = self.people(false)?.into_iter().filter(|p| !p.has_picture && p.photos > 0).map(|p| p.id).collect();
        let mut best = self.connection().prepare_cached(
            "SELECT c.id, c.file, c.x, c.y, c.w, c.h FROM faces c JOIN files f ON f.key = c.file JOIN roots r ON r.id = f.root
             WHERE c.person = ?1 AND f.state = ?2 AND r.online ORDER BY c.sure DESC, c.score * min(c.w * c.h, 0.1) DESC LIMIT 1",
        )?;
        let mut found = Vec::new();
        for person in people {
            if found.len() == limit {
                break;
            }
            let face = best
                .query_row(params![person, state_code(State::Ok)], |r| {
                    Ok((r.get(0)?, r.get::<_, i64>(1)?, [r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?]))
                })
                .optional()?;
            if let Some((face, file, place)) = face {
                if let Some(file) = self.get(file)? {
                    found.push((person, face, file, place));
                }
            }
        }
        Ok(found)
    }

    /// The face that shows a person best, to stand in for a portrait.
    pub fn best_face(&self, person: i64) -> Result<Option<StoredFace>> {
        self.connection()
            .prepare_cached(&format!(
                "SELECT {FACE_COLUMNS} FROM faces WHERE person = ? ORDER BY sure DESC, score * min(w * h, 0.1) DESC LIMIT 1"
            ))?
            .query_row([person], face_row)
            .optional()
    }

    pub(crate) fn put_picture(&mut self, person: i64, face: i64, picture: &[u8]) -> Result<()> {
        // Only if the face is still this person's: a correction may have come in between.
        self.connection().execute(
            "UPDATE people SET cover_face = ?2, picture = ?3 WHERE id = ?1
             AND EXISTS (SELECT 1 FROM faces WHERE id = ?2 AND person = ?1)",
            params![person, face, picture],
        )?;
        Ok(())
    }

    pub fn faces_of(&self, file: i64) -> Result<Vec<StoredFace>> {
        self.connection()
            .prepare_cached(&format!("SELECT {FACE_COLUMNS} FROM faces WHERE file = ? ORDER BY id"))?
            .query_map([file], face_row)?
            .collect()
    }

    pub fn faces_of_person(&self, person: i64) -> Result<Vec<StoredFace>> {
        self.connection()
            .prepare_cached(&format!("SELECT {FACE_COLUMNS} FROM faces WHERE person = ? ORDER BY file, id"))?
            .query_map([person], face_row)?
            .collect()
    }

    pub fn face(&self, id: i64) -> Result<Option<StoredFace>> {
        self.connection()
            .prepare_cached(&format!("SELECT {FACE_COLUMNS} FROM faces WHERE id = ?"))?
            .query_row([id], face_row)
            .optional()
    }

    /// The people the user said this face is not.
    pub fn rejected(&self, face: i64) -> Result<Vec<i64>> {
        self.connection()
            .prepare_cached("SELECT person FROM not_person WHERE face = ? ORDER BY person")?
            .query_map([face], |r| r.get(0))?
            .collect()
    }

    /// Photos looked at, all photos that can be looked at, and faces found. Counts everything,
    /// so it is not for every frame.
    pub fn face_counts(&self) -> Result<(u64, u64, u64)> {
        self.connection().query_row(
            "SELECT (SELECT count(*) FROM face_checks c JOIN files f ON f.key = c.file JOIN roots r ON r.id = f.root
                     WHERE f.state = ?2 AND r.online AND c.fault IS NOT 'look again' AND c.fault IS NOT 'print again'),
                    (SELECT count(*) FROM files f JOIN roots r ON r.id = f.root WHERE f.kind = ?1 AND f.state = ?2 AND r.online),
                    (SELECT count(*) FROM faces)",
            params![kind_code(Kind::Photo), state_code(State::Ok)],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64)),
        )
    }

    /// Photos whose faces could not be looked for.
    pub fn face_failures(&self) -> Result<u64> {
        self.connection()
            .query_row("SELECT count(*) FROM face_checks WHERE fault IS NOT NULL AND fault NOT IN ('look again', 'print again')", [], |r| r.get::<_, i64>(0))
            .map(|n| n as u64)
    }

    /// Makes a correction. Returns the new person's id for `NewPerson`.
    pub fn edit(&mut self, edit: &Edit) -> Result<Option<i64>> {
        let tx = self.transaction()?;
        let made = apply(&tx, edit)?;
        tx.commit()?;
        Ok(made)
    }

    /// Makes a correction, and returns with it what `restore` needs to take it back.
    pub fn edit_undoable(&mut self, edit: &Edit) -> Result<(Option<i64>, Snapshot)> {
        let tx = self.transaction()?;
        let before = snapshot(&tx, edit)?;
        let made = apply(&tx, edit)?;
        tx.commit()?;
        Ok((made, before))
    }

    /// Puts everything back as it was. Faces of photos that went since then are left out.
    pub fn restore(&mut self, s: &Snapshot) -> Result<()> {
        let tx = self.transaction()?;
        for (id, name, cover, picture) in &s.people {
            tx.prepare_cached("INSERT OR REPLACE INTO people (id, name, cover_face, picture) VALUES (?, ?, ?, ?)")?
                .execute(params![id, name, cover, picture])?;
        }
        for (face, person, sure) in &s.faces {
            tx.prepare_cached("UPDATE faces SET person = ?, sure = ? WHERE id = ?")?.execute(params![person, sure, face])?;
            tx.prepare_cached("DELETE FROM not_person WHERE face = ?")?.execute([face])?;
        }
        for p in &s.of {
            tx.prepare_cached("DELETE FROM not_person WHERE person = ?")?.execute([p])?;
        }
        for (face, person) in &s.rejected {
            tx.prepare_cached("INSERT OR IGNORE INTO not_person SELECT id, ?2 FROM faces WHERE id = ?1")?.execute([face, person])?;
        }
        tidy(&tx)?;
        tx.commit()
    }

    /// Named people whose name, spelled in any of the usual ways, passes the test.
    fn named(&self, fits: impl Fn(&str) -> bool) -> Result<Vec<Person>> {
        let mut names = self.connection().prepare_cached("SELECT id, name, cover_face, picture IS NOT NULL FROM people WHERE name != ''")?;
        let mut photos = self.connection().prepare_cached("SELECT count(DISTINCT file) FROM faces WHERE person = ?")?;
        let mut found = Vec::new();
        for p in names.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?)))? {
            let (id, name, cover_face, has_picture) = p?;
            if fits(&simple(&name)) {
                let photos = photos.query_row([id], |r| r.get::<_, i64>(0))? as u64;
                found.push(Person { id, name, photos, cover_face, has_picture });
            }
        }
        found.sort_by_key(|p| std::cmp::Reverse(p.photos));
        Ok(found)
    }

    /// Named people whose name has this text in it, most photos first.
    pub fn people_named(&self, text: &str) -> Result<Vec<Person>> {
        let text = simple(text);
        if text.is_empty() {
            return Ok(Vec::new());
        }
        self.named(|name| name.contains(&text))
    }

    /// Another person who already has this name.
    pub fn same_name(&self, name: &str, person: i64) -> Result<Option<Person>> {
        let name = simple(name);
        if name.is_empty() {
            return Ok(None);
        }
        Ok(self.named(|n| n == name)?.into_iter().find(|p| p.id != person))
    }

    /// The people for the People page: named ones by name, then the others, most photos first.
    pub fn people(&self, everyone: bool) -> Result<Vec<Person>> {
        self.connection()
            .prepare_cached(
                "SELECT p.id, p.name, coalesce(n.photos, 0) AS photos, p.cover_face, p.picture IS NOT NULL FROM people p
                 LEFT JOIN (SELECT person, count(DISTINCT file) AS photos FROM faces WHERE person IS NOT NULL GROUP BY person) n
                 ON n.person = p.id
                 WHERE ?1 OR p.name != '' OR photos >= ?2
                 ORDER BY p.name = '', p.name COLLATE NOCASE, photos DESC, p.id",
            )?
            .query_map(params![everyone, SHOWN_FROM], person_row)?
            .collect()
    }

    pub fn person(&self, id: i64) -> Result<Option<Person>> {
        self.connection()
            .prepare_cached(
                "SELECT id, name, (SELECT count(DISTINCT file) FROM faces WHERE person = ?1), cover_face, picture IS NOT NULL
                 FROM people WHERE id = ?1",
            )?
            .query_row([id], person_row)
            .optional()
    }

    /// Every file a person is in, newest first, each once.
    pub fn person_files(&self, person: i64) -> Result<Vec<FileRow>> {
        self.connection()
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 WHERE f.key IN (SELECT file FROM faces WHERE person = ?) ORDER BY f.order_id DESC"
            ))?
            .query_map([person], file_row)?
            .collect()
    }

    /// Deletes every face, person, name and correction, and turns faces off. What was deleted
    /// is overwritten in the library file and cut out of its log file.
    pub fn delete_all_faces(&mut self) -> Result<()> {
        self.connection().pragma_update(None, "secure_delete", true)?;
        let deleted = (|| {
            let tx = self.transaction()?;
            tx.execute_batch(
                "DELETE FROM faces; DELETE FROM face_checks; DELETE FROM people; DELETE FROM not_person;
                 DELETE FROM face_cells; DELETE FROM facts;
                 INSERT INTO facts (name, value) VALUES ('faces', 0);",
            )?;
            tx.commit()
        })();
        self.connection().pragma_update(None, "secure_delete", false)?;
        deleted?;
        // Another thread may be reading at this moment: wait for a gap, but not for ever.
        for _ in 0..50 {
            let busy: i64 = self.connection().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
            if busy == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Ok(())
    }
}
