//! Groups faces into people. Everything here is a suggestion: what the user said (`sure`) is
//! never changed, and each write checks that again at the moment it is made.

use crate::face_store::FaceStore;
use crate::faces::DIM;
use crate::library::Library;
use rusqlite::{params, OptionalExtension, Result};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// How alike two faces must be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    /// Enough to put faces together, shown as "Strong match".
    pub strong: f32,
    /// Worth asking about, shown as "Possible match".
    pub possible: f32,
}

impl Levels {
    /// For the matcher's 128 numbers. On public photos 1 in 10,000 pairs of two people scores
    /// 0.363 or more, but in the user's photos two people in one photo score much higher (1 in
    /// 1,000 at 0.528, 1 in 100 at 0.348). Set where SFace's levels from the user's own answers
    /// fall on that scale. Each library tunes them from its confirmed people
    /// (`accuracy::tuned_levels`). See docs/results/face-accuracy.md.
    pub const DEFAULT: Levels = Levels { strong: 0.48, possible: 0.38 };
}

/// A known face near the one being placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    pub person: i64,
    pub score: f32,
}

/// A person's score is the average of this many of their most alike faces.
const VOTES: usize = 3;
/// Faces looked at around each face.
const NEAR: usize = 50;
/// Faces that speak for a whole group.
const SAMPLE: usize = 10;

fn average_best(scores: &mut [f32]) -> f32 {
    scores.sort_by(|a, b| b.total_cmp(a));
    let best = &scores[..scores.len().min(VOTES)];
    best.iter().sum::<f32>() / best.len().max(1) as f32
}

/// The person a face belongs to, or `None` if nobody is alike enough. One alike face is not
/// enough for a person with several: that would chain two people together.
pub fn choose(near: &[Neighbour], strong: f32) -> Option<i64> {
    let mut by_person: HashMap<i64, Vec<f32>> = HashMap::new();
    for n in near {
        by_person.entry(n.person).or_default().push(n.score);
    }
    by_person
        .into_iter()
        .map(|(person, mut scores)| (average_best(&mut scores), person))
        .filter(|(score, _)| *score >= strong)
        .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
        .map(|(_, person)| person)
}

fn likeness(a: &[i8; DIM], b: &[i8; DIM]) -> f32 {
    a.iter().zip(b).map(|(x, y)| *x as i32 * *y as i32).sum::<i32>() as f32 / (127.0 * 127.0)
}

/// A face as grouping needs it.
struct Seen {
    id: i64,
    file: i64,
    person: Option<i64>,
    sure: bool,
    print: [i8; DIM],
}

impl Library {
    fn seen(&self, face: i64) -> Result<Option<Seen>> {
        self.connection()
            .prepare_cached("SELECT id, file, person, sure, print FROM faces WHERE id = ?")?
            .query_row([face], |r| {
                let bytes = r.get_ref(4)?.as_blob()?;
                let print = std::array::from_fn(|i| bytes.get(i).map_or(0, |b| *b as i8));
                Ok(Seen { id: r.get(0)?, file: r.get(1)?, person: r.get(2)?, sure: r.get(3)?, print })
            })
            .optional()
    }

    /// People this face cannot be: those the user ruled out, and those already in its photo.
    fn ruled_out(&self, face: &Seen) -> Result<HashSet<i64>> {
        self.connection()
            .prepare_cached(
                "SELECT person FROM not_person WHERE face = ?1
                 UNION SELECT person FROM faces WHERE file = ?2 AND id != ?1 AND person IS NOT NULL",
            )?
            .query_map([face.id, face.file], |r| r.get(0))?
            .collect()
    }

    fn person_of(&self, face: i64) -> Result<Option<i64>> {
        self.connection()
            .prepare_cached("SELECT person FROM faces WHERE id = ?")?
            .query_row([face], |r| r.get(0))
            .optional()
            .map(Option::flatten)
    }

    /// Scores of the faces of `person` most like `print`, best `VOTES`.
    fn best_of(&self, person: i64, except: i64, print: &[i8; DIM]) -> Result<Vec<f32>> {
        let mut scores: Vec<f32> = self
            .connection()
            .prepare_cached("SELECT print FROM faces WHERE person = ? AND id != ? AND file NOT IN (SELECT file FROM face_checks WHERE fault = 'print again') LIMIT 1000")?
            .query_map([person, except], |r| {
                let bytes = r.get_ref(0)?.as_blob()?;
                Ok(likeness(print, &std::array::from_fn(|i| bytes.get(i).map_or(0, |b| *b as i8))))
            })?
            .collect::<Result<_>>()?;
        scores.sort_by(|a, b| b.total_cmp(a));
        scores.truncate(VOTES);
        Ok(scores)
    }

    /// Up to `SAMPLE` faces in the middle of a person's group, the least likely to be mistakes.
    fn core_faces(&self, person: i64) -> Result<Vec<i64>> {
        let all: Vec<(i64, [i8; DIM])> = self
            .connection()
            .prepare_cached("SELECT id, print FROM faces WHERE person = ? AND file NOT IN (SELECT file FROM face_checks WHERE fault = 'print again')")?
            .query_map([person], |r| {
                let bytes = r.get_ref(1)?.as_blob()?;
                Ok((r.get(0)?, std::array::from_fn(|i| bytes.get(i).map_or(0, |b| *b as i8))))
            })?
            .collect::<Result<_>>()?;
        let mean: [f32; DIM] = std::array::from_fn(|i| all.iter().map(|f| f.1[i] as f32).sum());
        let Some(mean) = crate::faces::pack(&mean) else { return Ok(Vec::new()) };
        let mut by_likeness: Vec<(f32, i64)> = all.iter().map(|(id, print)| (likeness(&mean, print), *id)).collect();
        by_likeness.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(by_likeness.into_iter().take(SAMPLE).map(|f| f.1).collect())
    }

    /// Up to `SAMPLE` faces that stand for a person: the user's own choices first, spread over time.
    fn sample(&self, person: i64) -> Result<Vec<i64>> {
        let all: Vec<(i64, bool)> = self
            .connection()
            .prepare_cached("SELECT c.id, c.sure FROM faces c JOIN files f ON f.key = c.file WHERE c.person = ?
                 AND c.file NOT IN (SELECT file FROM face_checks WHERE fault = 'print again') ORDER BY f.order_id")?
            .query_map([person], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        let spread = |ids: Vec<i64>, n: usize| -> Vec<i64> {
            if ids.len() <= n { ids } else { (0..n).map(|i| ids[i * ids.len() / n]).collect() }
        };
        let pick = |sure: bool| all.iter().filter(|f| f.1 == sure).map(|f| f.0).collect::<Vec<_>>();
        let mut chosen = spread(pick(true), SAMPLE);
        let more = SAMPLE - chosen.len();
        chosen.extend(spread(pick(false), more));
        Ok(chosen)
    }
}

/// Who a face looks like, leaving out `not`.
fn look(lib: &Library, store: &FaceStore, face: &Seen, not: &HashSet<i64>, extra: usize, strong: f32) -> Result<Option<i64>> {
    let mut near: HashMap<i64, Vec<f32>> = HashMap::new();
    for hit in store.near(&face.print, NEAR + extra, 1, 0.0) {
        if hit.face as i64 == face.id {
            continue;
        }
        if let Some(person) = lib.person_of(hit.face as i64)?.filter(|p| !not.contains(p)) {
            near.entry(person).or_default().push(hit.score);
        }
    }
    let mut votes = Vec::new();
    for (person, mut scores) in near {
        // With few of a person's faces nearby, the others may be unlike: ask them too.
        if scores.len() < VOTES && scores.iter().any(|s| *s >= strong) {
            scores = lib.best_of(person, face.id, &face.print)?;
        }
        votes.extend(scores.into_iter().map(|score| Neighbour { person, score }));
    }
    Ok(choose(&votes, strong))
}

/// Gives each of these faces a person: the one they look like, or a new unnamed one.
pub fn place_faces(lib: &mut Library, store: &FaceStore, faces: &[i64], levels: &Levels) -> Result<()> {
    place_faces_watched(lib, store, faces, levels, &|| {})
}

/// As `place_faces`, calling `between` after choosing and before saving. For tests.
pub fn place_faces_watched(lib: &mut Library, store: &FaceStore, faces: &[i64], levels: &Levels, between: &dyn Fn()) -> Result<()> {
    for id in faces {
        let Some(face) = lib.seen(*id)?.filter(|f| f.person.is_none() && !f.sure) else { continue };
        let not = lib.ruled_out(&face)?;
        let chosen = look(lib, store, &face, &not, 0, levels.strong)?;
        between();
        let tx = lib.transaction()?;
        // The user may have answered meanwhile, or joined the chosen person to another.
        let person = match chosen {
            Some(p) => p,
            None => {
                tx.prepare_cached("INSERT INTO people DEFAULT VALUES")?.execute([])?;
                tx.last_insert_rowid()
            }
        };
        let saved = tx
            .prepare_cached(
                "UPDATE faces SET person = ?1 WHERE id = ?2 AND person IS NULL AND sure = 0
                 AND EXISTS (SELECT 1 FROM people WHERE id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM not_person WHERE face = ?2 AND person = ?1)",
            )?
            .execute([person, *id])?;
        // Not saved: the face is as the user left it, or is placed with the next scan.
        if saved == 1 { tx.commit()? } else { tx.rollback()? }
    }
    Ok(())
}

/// Places every face that has no person yet, for example after a stop in the middle.
pub fn place_the_rest(lib: &mut Library, store: &FaceStore, levels: &Levels, stop: &AtomicBool) -> Result<()> {
    let mut after = 0;
    loop {
        let ids: Vec<i64> = lib
            .connection()
            .prepare_cached("SELECT id FROM faces WHERE person IS NULL AND id > ? ORDER BY id LIMIT 500")?
            .query_map([after], |r| r.get(0))?
            .collect::<Result<_>>()?;
        let Some(last) = ids.last() else { return Ok(()) };
        after = *last;
        for part in ids.chunks(16) {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            place_faces(lib, store, part, levels)?;
        }
    }
}

/// The newest person already compared with all others.
const JOINED: &str = "joined up to";

/// Joins unnamed groups that turn out to be the same person as another. Only groups made since
/// the last time are looked at. Returns how many were joined.
pub fn join_groups(lib: &mut Library, store: &FaceStore, levels: &Levels, stop: &AtomicBool) -> Result<usize> {
    let from = lib.fact(JOINED)?.unwrap_or(0);
    let newest: i64 = lib.connection().query_row("SELECT coalesce(max(id), 0) FROM people", [], |r| r.get(0))?;
    let mut joined = 0;
    // Joining two groups can make it clear where a third belongs.
    for _ in 0..4 {
        let more = join_round(lib, store, levels, from, stop)?;
        joined += more;
        if stop.load(Ordering::Relaxed) {
            return Ok(joined);
        }
        if more == 0 {
            break;
        }
    }
    lib.set_fact(JOINED, newest)?;
    Ok(joined)
}

fn join_round(lib: &mut Library, store: &FaceStore, levels: &Levels, from: i64, stop: &AtomicBool) -> Result<usize> {
    // A group the user has touched is left as it is; others may still join it.
    let groups: Vec<i64> = lib
        .connection()
        .prepare(
            "SELECT id FROM people WHERE id > ? AND name = ''
             AND NOT EXISTS (SELECT 1 FROM faces WHERE person = people.id AND sure = 1) ORDER BY id DESC",
        )?
        .query_map([from], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let mut joined = 0;
    for group in groups {
        if stop.load(Ordering::Relaxed) {
            return Ok(joined);
        }
        let own: i64 = lib.connection().prepare_cached("SELECT count(*) FROM faces WHERE person = ?")?.query_row([group], |r| r.get(0))?;
        let sample = lib.sample(group)?;
        let mut votes: HashMap<i64, usize> = HashMap::new();
        for id in &sample {
            let Some(face) = lib.seen(*id)? else { continue };
            let mut not = lib.ruled_out(&face)?;
            not.insert(group);
            if let Some(p) = look(lib, store, &face, &not, own.min(2_000) as usize, levels.strong)? {
                *votes.entry(p).or_default() += 1;
            }
        }
        let Some((other, _)) = votes.into_iter().find(|(_, n)| n * 2 > sample.len()) else { continue };
        let tx = lib.transaction()?;
        // Apart by the user's word, or seen together in one photo: two people.
        let apart: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM not_person n JOIN faces c ON c.id = n.face
                            WHERE (n.person = ?1 AND c.person = ?2) OR (n.person = ?2 AND c.person = ?1))
                 OR EXISTS (SELECT 1 FROM faces a JOIN faces b ON b.file = a.file WHERE a.person = ?1 AND b.person = ?2)
                 OR EXISTS (SELECT 1 FROM faces WHERE person = ?1 AND sure = 1)
                 OR EXISTS (SELECT 1 FROM people WHERE id = ?1 AND name != '')
                 OR NOT EXISTS (SELECT 1 FROM people WHERE id = ?2)",
            [group, other],
            |r| r.get(0),
        )?;
        if apart {
            continue;
        }
        tx.execute("UPDATE faces SET person = ?2 WHERE person = ?1", [group, other])?;
        tx.execute("INSERT OR IGNORE INTO not_person SELECT face, ?2 FROM not_person WHERE person = ?1", [group, other])?;
        tx.execute("DELETE FROM not_person WHERE person = ?", [group])?;
        tx.execute("DELETE FROM people WHERE id = ?", [group])?;
        tx.commit()?;
        joined += 1;
    }
    Ok(joined)
}

/// Groups again, for example with other levels. Names, corrections and confirmed faces stay.
pub fn regroup(lib: &mut Library, store: &FaceStore, levels: &Levels, stop: &AtomicBool) -> Result<()> {
    // A person the user named, or ruled out for some face, must not disappear: the middle of
    // the group stays together, and the others find their way back to it.
    let touched: Vec<i64> = lib
        .connection()
        .prepare("SELECT id FROM people WHERE name != '' OR id IN (SELECT person FROM not_person)")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let mut kept = Vec::new();
    for person in touched {
        kept.extend(lib.core_faces(person)?);
    }
    let tx = lib.transaction()?;
    tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS kept_faces (id INTEGER PRIMARY KEY); DELETE FROM kept_faces;")?;
    for id in kept {
        tx.prepare_cached("INSERT OR IGNORE INTO kept_faces VALUES (?)")?.execute([id])?;
    }
    tx.execute("UPDATE faces SET person = NULL WHERE sure = 0 AND id NOT IN (SELECT id FROM kept_faces)", [])?;
    crate::people::tidy(&tx)?;
    tx.commit()?;
    lib.set_fact(JOINED, 0)?;
    place_the_rest(lib, store, levels, stop)?;
    join_groups(lib, store, levels, stop)?;
    Ok(())
}

/// Faces that may be this person, for the user to answer, best first: (face, score).
pub fn unsure(lib: &Library, store: &FaceStore, person: i64, levels: &Levels, limit: usize) -> Result<Vec<(i64, f32)>> {
    let mut best: HashMap<i64, f32> = HashMap::new();
    for id in lib.sample(person)? {
        let Some(face) = lib.seen(id)? else { continue };
        for hit in store.near(&face.print, 500, 2, levels.possible) {
            let score = best.entry(hit.face as i64).or_insert(hit.score);
            *score = score.max(hit.score);
        }
    }
    let mut best: Vec<(i64, f32)> = best.into_iter().collect();
    best.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    // Not theirs already, not ruled out, not another named person's, not from a photo they are in.
    let mut open = lib.connection().prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM faces c LEFT JOIN people p ON p.id = c.person
             WHERE c.id = ?1 AND c.sure = 0 AND c.person IS NOT ?2 AND coalesce(p.name, '') = ''
             AND NOT EXISTS (SELECT 1 FROM not_person WHERE face = ?1 AND person = ?2)
             AND NOT EXISTS (SELECT 1 FROM faces o WHERE o.file = c.file AND o.person = ?2))",
    )?;
    let mut offered = Vec::new();
    for (id, score) in best {
        if offered.len() == limit {
            break;
        }
        if open.query_row(params![id, person], |r| r.get::<_, bool>(0))? {
            offered.push((id, score));
        }
    }
    Ok(offered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Face;
    use crate::helper::FoundFace;
    use crate::library::{DateSource, Entry, Kind};

    /// How long grouping takes. Run with: cargo test --release -p mf-core --lib -- --ignored grouping_speed --nocapture
    #[test]
    #[ignore = "measures speed"]
    fn grouping_speed() {
        const N: u64 = 100_000;
        let d = tempfile::tempdir().unwrap();
        let mut lib = Library::create(&d.path().join("lib.db"), "pass word").unwrap();
        lib.add_root(d.path(), None).unwrap();
        let mut s = 88172645463325252u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 40) as f32 / (1u64 << 23) as f32 - 1.0
        };
        let people: Vec<[f32; DIM]> = (0..N / 50).map(|_| std::array::from_fn(|_| next())).collect();
        let files: Vec<Entry> = (0..N as i64).map(|i| Entry {
            root: 1, rel: format!("{i}.jpg"), kind: Kind::Photo, size: 1, modified: 1, taken_at: i,
            date_source: DateSource::Inside, cloud_only: false, text: String::new(),
        }).collect();
        let keys = lib.upsert(&files).unwrap();
        let store = FaceStore::default();
        for (i, k) in keys.iter().enumerate() {
            let print = crate::faces::pack(&people[i * 7919 % people.len()].map(|c| c + 0.6 * next())).unwrap();
            let face = Face { x: 0.0, y: 0.0, w: 0.1, h: 0.1, points: [[0.0; 2]; 5], score: 0.9 };
            let ids = lib.put_faces(*k, None, &[FoundFace { face, print }]).unwrap();
            store.add(&[(ids[0], print)]);
        }
        let go = AtomicBool::new(false);
        let start = std::time::Instant::now();
        place_the_rest(&mut lib, &store, &Levels::DEFAULT, &go).unwrap();
        let placed = start.elapsed();
        join_groups(&mut lib, &store, &Levels::DEFAULT, &go).unwrap();
        println!("{N} faces placed in {placed:?}, joined in {:?}, {} people", start.elapsed() - placed, lib.people(true).unwrap().len());
    }
}
