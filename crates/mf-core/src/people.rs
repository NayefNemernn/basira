//! Faces found in photos and the people they belong to, inside the encrypted library.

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

const FACE_COLUMNS: &str = "id, file, x, y, w, h, score, person, sure";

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

    /// Photos on connected drives not looked at for faces yet, newest first.
    pub fn needs_faces(&self, limit: usize) -> Result<Vec<FileRow>> {
        self.connection()
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 LEFT JOIN face_checks c ON c.file = f.key
                 WHERE f.kind = ?1 AND f.state = ?2 AND r.online AND c.file IS NULL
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
                 AND f.kind = ?3 AND f.state = ?4 AND r.online AND c.file IS NULL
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
        self.connection().execute(
            "INSERT OR REPLACE INTO face_checks (file, faces, fault) VALUES (?, 0, ?)",
            params![file, fault],
        )?;
        Ok(())
    }

    pub fn faces_of(&self, file: i64) -> Result<Vec<StoredFace>> {
        self.connection()
            .prepare_cached(&format!("SELECT {FACE_COLUMNS} FROM faces WHERE file = ? ORDER BY id"))?
            .query_map([file], face_row)?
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
                     WHERE f.state = ?2 AND r.online),
                    (SELECT count(*) FROM files f JOIN roots r ON r.id = f.root WHERE f.kind = ?1 AND f.state = ?2 AND r.online),
                    (SELECT count(*) FROM faces)",
            params![kind_code(Kind::Photo), state_code(State::Ok)],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64)),
        )
    }

    /// Makes a correction. Returns the new person's id for `NewPerson`.
    pub fn edit(&mut self, edit: &Edit) -> Result<Option<i64>> {
        let tx = self.transaction()?;
        let made = apply(&tx, edit)?;
        tx.commit()?;
        Ok(made)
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
            .query_map(params![everyone, SHOWN_FROM], |r| {
                Ok(Person {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    photos: r.get::<_, i64>(2)? as u64,
                    cover_face: r.get(3)?,
                    has_picture: r.get(4)?,
                })
            })?
            .collect()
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
