//! How well faces are told apart in this library, measured on people the user has confirmed.
//! Everything that leaves here is a number: no names, files, folders or dates.
use crate::faces::{SAME_PERSON, similarity};
use crate::grouping::Levels;
use crate::library::Library;
use rusqlite::Result;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Photos closer in time than this are often nearly the same picture.
const APART: i64 = 10 * 60;
/// Faces more alike than this are the same picture saved twice, such as a resized copy.
const SAME_PICTURE: f32 = 0.97;
const SAME_PER_PERSON: usize = 200;
/// Enough for millions of pairs without a long wait.
const MOST_FACES: usize = 3_000;
const MOST_PHOTOS: usize = 20_000;
const FEWEST_SAME: usize = 300;
/// Levels are tuned only from this many confirmed people, so two unlike people cannot lower them.
const FEWEST_PEOPLE: usize = 10;
/// The most a library's answers may lower a level below the matcher's own.
const MOST_LOWER: f32 = 0.05;
const FEWEST_DIFFERENT: usize = 20_000;

/// How alike pairs of faces are, from -1 to 1.
#[derive(Clone, Debug, Default)]
pub struct Pairs {
    pub same: Vec<f32>,
    pub different: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Suggested {
    pub levels: Levels,
    /// Shares of the same pairs at or above each level.
    pub found_strong: f32,
    pub found_possible: f32,
    /// Shares of the different pairs at or above each level.
    pub wrong_strong: f32,
    pub wrong_possible: f32,
}

struct Known {
    person: i64,
    file: i64,
    taken_at: i64,
    content: Option<i64>,
    print: Vec<i8>,
}

/// At most `most` of the items, spread evenly over all of them.
fn spread<T>(items: Vec<T>, most: usize) -> Vec<T> {
    let n = items.len();
    if n <= most {
        return items;
    }
    items.into_iter().enumerate().filter(|(i, _)| i * most / n != (i + 1) * most / n).map(|(_, x)| x).collect()
}

fn print(bytes: Vec<u8>) -> Vec<i8> {
    bytes.into_iter().map(|b| b as i8).collect()
}

fn confirmed(lib: &Library) -> Result<Vec<Known>> {
    lib.connection()
        .prepare(
            "SELECT a.person, a.file, f.taken_at, c.content, a.print FROM faces a
             JOIN files f ON f.key = a.file LEFT JOIN face_checks c ON c.file = a.file
             WHERE a.sure = 1 AND a.person IS NOT NULL ORDER BY a.person, f.taken_at, a.id",
        )?
        .query_map([], |r| Ok(Known { person: r.get(0)?, file: r.get(1)?, taken_at: r.get(2)?, content: r.get(3)?, print: print(r.get(4)?) }))?
        .collect()
}

/// Pairs known to be the same person, and pairs known to be two people.
pub fn pairs(lib: &Library) -> Result<Pairs> {
    let known = confirmed(lib)?;
    let mut found = Pairs::default();
    for one in known.chunk_by(|a, b| a.person == b.person) {
        // Spread over the person's photos, so that a few of them do not decide everything.
        let one = spread(one.iter().collect(), 200);
        let mut scores = Vec::new();
        for (i, a) in one.iter().enumerate() {
            for b in &one[i + 1..] {
                let copy = a.content.is_some() && a.content == b.content;
                if (a.taken_at - b.taken_at).abs() > APART && !copy {
                    let s = similarity(&a.print, &b.print);
                    if s < SAME_PICTURE {
                        scores.push(s);
                    }
                }
            }
        }
        found.same.extend(spread(scores, SAME_PER_PERSON));
    }
    let known = spread(known, MOST_FACES);
    let mut counted = HashSet::new();
    for (i, a) in known.iter().enumerate() {
        for b in known[i + 1..].iter().filter(|b| b.person != a.person) {
            if a.file == b.file {
                counted.insert(a.file);
            }
            found.different.push(similarity(&a.print, &b.print));
        }
    }
    // Two faces in one photo are two people, whoever they are.
    let mut photos: HashMap<i64, Vec<Vec<i8>>> = HashMap::new();
    let mut rows = lib.connection().prepare(
        "SELECT file, print FROM faces WHERE file IN
         (SELECT file FROM face_checks WHERE faces > 1 ORDER BY file LIMIT ?) ORDER BY id",
    )?;
    for row in rows.query_map([MOST_PHOTOS as i64], |r| Ok((r.get::<_, i64>(0)?, print(r.get(1)?))))? {
        let (file, print) = row?;
        if !counted.contains(&file) {
            photos.entry(file).or_default().push(print);
        }
    }
    for faces in photos.into_values() {
        let faces = spread(faces, 20);
        for (i, a) in faces.iter().enumerate() {
            found.different.extend(faces[i + 1..].iter().map(|b| similarity(a, b)));
        }
    }
    Ok(found)
}

fn share(scores: &[f32], level: f32) -> f32 {
    scores.iter().filter(|s| **s >= level).count() as f32 / scores.len().max(1) as f32
}

/// The lowest level, to three decimals, that at most one in `one_in` different pairs reaches.
/// `different` is sorted, highest first.
fn lowest(different: &[f32], one_in: usize) -> f32 {
    let first_refused = different[different.len() / one_in];
    ((first_refused * 1000.0).floor() / 1000.0 + 0.001).max(SAME_PERSON)
}

/// Match levels that fit this library, or `None` if too little is confirmed to say.
pub fn suggest(pairs: &Pairs) -> Option<Suggested> {
    if pairs.same.len() < FEWEST_SAME || pairs.different.len() < FEWEST_DIFFERENT {
        return None;
    }
    let mut different = pairs.different.clone();
    different.sort_by(|a, b| b.total_cmp(a));
    let levels = Levels { strong: lowest(&different, 10_000), possible: lowest(&different, 1_000) };
    Some(Suggested {
        levels,
        found_strong: share(&pairs.same, levels.strong),
        found_possible: share(&pairs.same, levels.possible),
        wrong_strong: share(&different, levels.strong),
        wrong_possible: share(&different, levels.possible),
    })
}

/// Levels from this library's confirmed people, if enough is confirmed and they differ from
/// `now` by at least 0.01. Small steps are left alone, since each change groups faces again.
pub fn tuned_levels(lib: &Library, now: &Levels) -> Result<Option<Levels>> {
    let people = confirmed(lib)?.chunk_by(|a, b| a.person == b.person).count();
    if people < FEWEST_PEOPLE {
        return Ok(None);
    }
    let Some(mut s) = suggest(&pairs(lib)?) else { return Ok(None) };
    // A library's own answers may make matching stricter, but looser only a little.
    s.levels.strong = s.levels.strong.max(Levels::DEFAULT.strong - MOST_LOWER);
    s.levels.possible = s.levels.possible.max(Levels::DEFAULT.possible - MOST_LOWER).min(s.levels.strong);
    let moved = (s.levels.strong - now.strong).abs().max((s.levels.possible - now.possible).abs());
    Ok((moved >= 0.01).then_some(s.levels))
}

/// The measurement as text, for the user to pass on. Numbers only.
pub fn report(lib: &Library) -> Result<String> {
    let known = confirmed(lib)?;
    let people = known.chunk_by(|a, b| a.person == b.person).count();
    let (done, all, found) = lib.face_counts()?;
    let pairs = pairs(lib)?;
    let mut t = String::from("Basira accuracy report. Numbers only: no names, files, folders or dates.\n\n");
    let _ = writeln!(t, "Photos checked for faces: {done} of {all}\nCould not be checked: {}\nFaces found: {found}", lib.face_failures()?);
    let _ = writeln!(t, "People confirmed: {people}\nFaces confirmed: {}", known.len());
    let _ = writeln!(t, "Pairs of the same person: {}\nPairs of different people: {}\n", pairs.same.len(), pairs.different.len());
    let line = |name: &str, level: f32| {
        format!("{name}: level {level:.3}, finds {:.2}% of same pairs, passes {:.4}% of different pairs\n", share(&pairs.same, level) * 100.0, share(&pairs.different, level) * 100.0)
    };
    let now = lib.levels()?;
    t += &line("Strong now", now.strong);
    t += &line("Possible now", now.possible);
    match suggest(&pairs) {
        Some(s) => {
            t += &line("Strong suggested", s.levels.strong);
            t += &line("Possible suggested", s.levels.possible);
        }
        None => {
            let _ = writeln!(t, "Too little is confirmed to suggest levels: at least {FEWEST_SAME} same and {FEWEST_DIFFERENT} different pairs are needed.");
        }
    }
    t += "\nScore from, same pairs, different pairs\n";
    for step in -4..20 {
        let (low, high) = (step as f32 * 0.05, (step + 1) as f32 * 0.05);
        // The ends take in everything beyond them.
        let count = |all: &[f32]| all.iter().filter(|s| (**s >= low || step == -4) && (**s < high || step == 19)).count();
        let _ = writeln!(t, "{low:.2}, {}, {}", count(&pairs.same), count(&pairs.different));
    }
    Ok(t)
}

/// A confirmed face where it is in its photo, for comparing matchers.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedFace {
    pub file: i64,
    pub person: i64,
    /// Left, top, width and height, as shares of the photo.
    pub place: [f32; 4],
    pub taken_at: i64,
    pub content: Option<i64>,
}

/// Every confirmed face, photo by photo.
pub fn confirmed_faces(lib: &Library) -> Result<Vec<ConfirmedFace>> {
    lib.connection()
        .prepare(
            "SELECT a.file, a.person, a.x, a.y, a.w, a.h, f.taken_at, c.content FROM faces a
             JOIN files f ON f.key = a.file LEFT JOIN face_checks c ON c.file = a.file
             WHERE a.sure = 1 AND a.person IS NOT NULL ORDER BY a.file, a.id",
        )?
        .query_map([], |r| {
            Ok(ConfirmedFace {
                file: r.get(0)?,
                person: r.get(1)?,
                place: [r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?],
                taken_at: r.get(6)?,
                content: r.get(7)?,
            })
        })?
        .collect()
}

/// Photos with at least one face, for comparing matchers on faces nobody has named.
pub fn photos_with_faces(lib: &Library) -> Result<Vec<(i64, i64)>> {
    lib.connection()
        .prepare("SELECT c.file, f.taken_at FROM face_checks c JOIN files f ON f.key = c.file WHERE c.faces > 0 ORDER BY c.file")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}
