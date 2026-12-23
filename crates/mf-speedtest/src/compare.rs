//! Compares face matchers on the people the user has confirmed in their own library.
//! Everything written out is a number: no names, files, folders, dates or pictures.

use image::RgbImage;
use mf_core::engine::{aligned, Engine, Face, Look, Model};
use mf_core::library::Library;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Photos closer in time than this are often nearly the same picture.
const APART: i64 = 10 * 60;
/// A confirmed face is the found face whose box shares at least this much with it.
const SAME_BOX: f32 = 0.4;
/// Enough different pairs for a level of one in 10,000, without a long wait.
const MOST_FACES: usize = 3_000;
const SAME_PER_PERSON: usize = 20_000;

/// How a matcher wants the face's pixels.
#[derive(Clone, Copy, PartialEq)]
enum Input {
    /// 0 to 255, as Basira's matcher today.
    Plain,
    /// -1 to 1.
    Centred,
}

struct Matcher {
    name: String,
    model: Model,
    input: Input,
    mirror: bool,
    took: Duration,
    runs: u32,
}

/// The faces of one person, or of nobody known.
struct Known {
    person: Option<i64>,
    file: i64,
    taken_at: i64,
    content: Option<i64>,
}

/// The shared area of two boxes as a share of the area they cover together.
fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / (a[2] * a[3] + b[2] * b[3] - w * h)
}

fn planes(face: &RgbImage, input: Input, mirror: bool) -> Vec<f32> {
    let side = face.width();
    let mut out = Vec::with_capacity(3 * (side * side) as usize);
    for c in 0..3 {
        for y in 0..side {
            for x in 0..side {
                let x = if mirror { side - 1 - x } else { x };
                let v = face.get_pixel(x, y)[c] as f32;
                out.push(if input == Input::Centred { (v - 127.5) / 127.5 } else { v });
            }
        }
    }
    out
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= len);
    v
}

fn print_of(m: &mut Matcher, face: &RgbImage) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let start = Instant::now();
    let shape = [1, 3, 112, 112];
    let mut v = m.model.run(&planes(face, m.input, false), &shape)?;
    if m.mirror {
        let w = m.model.run(&planes(face, m.input, true), &shape)?;
        v.iter_mut().zip(w).for_each(|(a, b)| *a += b);
    }
    m.took += start.elapsed();
    m.runs += 1;
    Ok(unit(v))
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// At most `most` of the items, spread evenly over all of them.
fn spread<T>(items: Vec<T>, most: usize) -> Vec<T> {
    let n = items.len();
    if n <= most {
        return items;
    }
    items.into_iter().enumerate().filter(|(i, _)| i * most / n != (i + 1) * most / n).map(|(_, x)| x).collect()
}

/// For each level of mistakes (one in `one_in` different pairs passing): the level, and the
/// share of same pairs it finds.
pub fn found_at(same: &[f32], different: &[f32], one_in: usize) -> (f32, f32) {
    let mut d = different.to_vec();
    d.sort_by(|a, b| b.total_cmp(a));
    let level = d.get(d.len() / one_in).copied().unwrap_or(1.0) + 1e-6;
    let found = same.iter().filter(|s| **s >= level).count() as f32 / same.len().max(1) as f32;
    (level, found)
}

fn read_password() -> std::io::Result<String> {
    print!("Basira password (it is not shown while you type): ");
    std::io::stdout().flush()?;
    let quiet = std::process::Command::new("stty").arg("-echo").stdin(std::process::Stdio::inherit()).status();
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    if quiet.is_ok() {
        let _ = std::process::Command::new("stty").arg("echo").stdin(std::process::Stdio::inherit()).status();
    }
    println!();
    read?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

pub fn run(home: &Path, models: &Path, library: &Path, out: &Path) -> crate::Outcome {
    let password = read_password()?;
    // A copy is read, so the library itself is never changed, even by an upgrade.
    let copy = std::env::temp_dir().join(format!("basira-compare-{}.db", std::process::id()));
    std::fs::copy(library, &copy)?;
    // Recent changes may still be in the journal beside it.
    let wal = PathBuf::from(format!("{}-wal", library.display()));
    if wal.is_file() {
        std::fs::copy(&wal, format!("{}-wal", copy.display()))?;
    }
    let result = compare(home, models, &copy, &password, out);
    let _ = std::fs::remove_file(&copy);
    for end in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(PathBuf::from(format!("{}{end}", copy.display())));
    }
    result
}

type Setup = (Engine, Vec<Matcher>);

fn matchers(home: &Path, models: &Path) -> Result<Setup, Box<dyn std::error::Error>> {
    let (system, runtime) = match std::env::consts::OS {
        "macos" => ("mac", "libonnxruntime.dylib"),
        "windows" => ("windows", "onnxruntime.dll"),
        _ if std::env::consts::ARCH == "aarch64" => ("linux-arm", "libonnxruntime.so"),
        _ => ("linux-x64", "libonnxruntime.so"),
    };
    let runtime = std::path::absolute(home.join("vendor/runtime").join(system).join(runtime))?;
    let basic = home.join("vendor/models");
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let engine = Engine::load(&runtime, &basic, cores)?;
    let mut matchers = Vec::new();
    let mut add = |name: &str, file: PathBuf, input: Input| -> crate::Outcome {
        if file.is_file() {
            let mirrors: &[bool] = if std::env::var_os("MF_NO_MIRROR").is_some() { &[false] } else { &[false, true] };
            for &mirror in mirrors {
                let name = if mirror { format!("{name}, with mirror") } else { name.to_string() };
                matchers.push(Matcher { name, model: engine.other_model(&file)?, input, mirror, took: Duration::ZERO, runs: 0 });
            }
        }
        Ok(())
    };
    add("Today's model (SFace)", basic.join("sface.onnx"), Input::Plain)?;
    add("EdgeFace base", models.join("edgeface_base.onnx"), Input::Centred)?;
    add("EdgeFace small", models.join("edgeface_s.onnx"), Input::Centred)?;
    add("AuraFace", models.join("glintr100.onnx"), Input::Centred)?;
    add("EdgeFace base, 128 numbers", models.join("edgeface_128.onnx"), Input::Plain)?;
    Ok((engine, matchers))
}

fn take(matchers: &mut [Matcher], prints: &mut [Vec<Vec<f32>>], img: &RgbImage, face: &Face) -> crate::Outcome {
    let upright = aligned(img, face);
    for (m, matcher) in matchers.iter_mut().enumerate() {
        prints[m].push(print_of(matcher, &upright)?);
    }
    Ok(())
}

fn compare(home: &Path, models: &Path, copy: &Path, password: &str, out: &Path) -> crate::Outcome {
    let lib = Library::open(copy, password).map_err(|_| "The password is wrong, or the library could not be read")?;
    let (mut engine, mut matchers) = matchers(home, models)?;

    // Every face, nobody named: only two faces in one photo are known to be two people.
    if std::env::var_os("MF_ALL_FACES").is_some() {
        let photos = mf_core::accuracy::photos_with_faces(&lib)?;
        println!("{} photos with faces. Comparing {} matchers.", photos.len(), matchers.len());
        let mut known: Vec<Known> = Vec::new();
        let mut prints: Vec<Vec<Vec<f32>>> = vec![Vec::new(); matchers.len()];
        for (n, (file, taken_at)) in photos.iter().enumerate() {
            if n % 200 == 0 && n > 0 {
                println!("{n} of {} photos", photos.len());
            }
            let img = lib.get(*file).ok().flatten().and_then(|row| lib.full_path(&row).ok()).and_then(|p| mf_core::picture::open_upright(&p, 1024).ok());
            let Some(img) = img else { continue };
            for face in engine.find_faces(&img, Look::Twice)? {
                take(&mut matchers, &mut prints, &img, &face)?;
                known.push(Known { person: None, file: *file, taken_at: *taken_at, content: None });
            }
        }
        let mut t = String::from("Basira face matcher comparison, all faces. Numbers only: no names, files, folders or dates.\n\n");
        let _ = writeln!(t, "Photos read: {}", photos.len());
        t += &table(&matchers, &prints, &known);
        std::fs::write(out, &t)?;
        println!("\n{t}\nSaved to {}", out.display());
        return Ok(());
    }
    // Confirmed faces, photo by photo.
    let confirmed = mf_core::accuracy::confirmed_faces(&lib)?;
    let photos: Vec<i64> = {
        let mut p: Vec<i64> = confirmed.iter().map(|c| c.file).collect();
        p.dedup();
        p
    };
    println!("{} confirmed faces in {} photos. Comparing {} matchers.", confirmed.len(), photos.len(), matchers.len());

    let mut known: Vec<Known> = Vec::new();
    let mut prints: Vec<Vec<Vec<f32>>> = vec![Vec::new(); matchers.len()];
    let (mut unread, mut unmatched) = (0, 0);
    let started = Instant::now();
    for (n, file) in photos.iter().enumerate() {
        if n % 100 == 0 && n > 0 {
            let left = started.elapsed().as_secs_f64() / n as f64 * (photos.len() - n) as f64;
            println!("{n} of {} photos, about {:.0} minutes left", photos.len(), left / 60.0);
        }
        let ours: Vec<_> = confirmed.iter().filter(|c| c.file == *file).collect();
        let img = lib.get(*file).ok().flatten().and_then(|row| lib.full_path(&row).ok()).and_then(|p| mf_core::picture::open_upright(&p, 1024).ok());
        let Some(img) = img else {
            unread += ours.len();
            continue;
        };
        let found: Vec<Face> = engine.find_faces(&img, Look::Twice)?;
        let mut used = vec![false; found.len()];
        let mut faces: Vec<(Option<i64>, &Face)> = Vec::new();
        for c in &ours {
            let best = found
                .iter()
                .enumerate()
                .filter(|(i, _)| !used[*i])
                .map(|(i, f)| (i, overlap(c.place, [f.x, f.y, f.w, f.h])))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((i, o)) if o >= SAME_BOX => {
                    used[i] = true;
                    faces.push((Some(c.person), &found[i]));
                }
                _ => unmatched += 1,
            }
        }
        // The other faces in the photo are other people, whoever they are.
        faces.extend(found.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, f)| (None, f)));
        let (taken_at, content) = (ours[0].taken_at, ours[0].content);
        for (person, face) in faces {
            take(&mut matchers, &mut prints, &img, face)?;
            known.push(Known { person, file: *file, taken_at, content });
        }
    }
    let mut t = String::from("Basira face matcher comparison. Numbers only: no names, files, folders or dates.\n\n");
    let _ = writeln!(t, "Photos read: {}\nConfirmed faces: {}\nConfirmed faces not found again: {}\nConfirmed faces in photos that could not be read: {unread}", photos.len(), confirmed.len(), unmatched);
    t += &table(&matchers, &prints, &known);
    std::fs::write(out, &t)?;
    println!("\n{t}\nSaved to {}", out.display());
    Ok(())
}

/// Compares the matchers on a folder with one folder of photos per person, such as LFW.
pub fn run_folder(home: &Path, models: &Path, folder: &Path, out: &Path) -> crate::Outcome {
    let (mut engine, mut matchers) = matchers(home, models)?;
    let mut people: Vec<PathBuf> = std::fs::read_dir(folder)?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    people.sort();
    let mut known: Vec<Known> = Vec::new();
    let mut prints: Vec<Vec<Vec<f32>>> = vec![Vec::new(); matchers.len()];
    let (mut photos, mut missed) = (0, 0);
    for (person, dir) in people.iter().enumerate() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        files.sort();
        for file in files {
            photos += 1;
            if photos % 1000 == 0 {
                println!("{photos} photos");
            }
            let Ok(img) = mf_core::picture::open_upright(&file, 1024) else { continue };
            // The person is the face nearest the middle.
            let found = engine.find_faces(&img, Look::Once)?;
            let middle = |f: &Face| ((f.x + f.w / 2.0 - 0.5).powi(2) + (f.y + f.h / 2.0 - 0.5).powi(2)) as f64;
            let Some(face) = found.iter().min_by(|a, b| middle(a).total_cmp(&middle(b))) else {
                missed += 1;
                continue;
            };
            take(&mut matchers, &mut prints, &img, face)?;
            known.push(Known { person: Some(person as i64), file: photos, taken_at: photos * 1000, content: None });
        }
    }
    // For working out a smaller fingerprint: every print, and whose face it is.
    if let Some(dir) = std::env::var_os("MF_DUMP").map(PathBuf::from) {
        std::fs::create_dir_all(&dir)?;
        let people: Vec<u8> = known.iter().flat_map(|k| k.person.unwrap_or(-1).to_le_bytes()).collect();
        std::fs::write(dir.join("people.bin"), people)?;
        for (m, matcher) in matchers.iter().enumerate() {
            let bytes: Vec<u8> = prints[m].iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(dir.join(format!("{m}.bin")), bytes)?;
            println!("{m}: {}", matcher.name);
        }
    }
    let mut t = String::from("Basira face matcher comparison on a public collection.\n\n");
    let _ = writeln!(t, "People: {}\nPhotos: {photos}\nNo face found: {missed}", people.len());
    t += &table(&matchers, &prints, &known);
    std::fs::write(out, &t)?;
    println!("\n{t}\nSaved to {}", out.display());
    Ok(())
}

/// The same pairs for every matcher, and how many of them each one gets right.
fn table(matchers: &[Matcher], prints: &[Vec<Vec<f32>>], known: &[Known]) -> String {
    let mut same_pairs = Vec::new();
    let mut by_person: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, k) in known.iter().enumerate() {
        if let Some(p) = k.person {
            by_person.entry(p).or_default().push(i);
        }
    }
    let mut persons: Vec<_> = by_person.into_iter().collect();
    persons.sort_by_key(|p| p.0);
    for (_, faces) in &persons {
        let mut mine = Vec::new();
        for (x, &a) in faces.iter().enumerate() {
            for &b in &faces[x + 1..] {
                let (ka, kb) = (&known[a], &known[b]);
                let copy = ka.content.is_some() && ka.content == kb.content;
                if (ka.taken_at - kb.taken_at).abs() > APART && !copy {
                    mine.push((a, b));
                }
            }
        }
        same_pairs.extend(spread(mine, SAME_PER_PERSON));
    }
    let people: Vec<usize> = spread(known.iter().enumerate().filter(|(_, k)| k.person.is_some()).map(|(i, _)| i).collect(), MOST_FACES);
    let mut different_pairs = Vec::new();
    for (x, &a) in people.iter().enumerate() {
        for &b in &people[x + 1..] {
            if known[a].person != known[b].person {
                different_pairs.push((a, b));
            }
        }
    }
    for (a, ka) in known.iter().enumerate() {
        for (b, kb) in known.iter().enumerate().skip(a + 1) {
            if ka.file == kb.file && (ka.person.is_none() || kb.person.is_none() || ka.person != kb.person) {
                different_pairs.push((a, b));
            }
        }
    }
    let mut t = String::new();
    let _ = writeln!(t, "Faces compared: {}\nPairs of the same person: {}\nPairs of different people: {}\n", known.len(), same_pairs.len(), different_pairs.len());
    let _ = writeln!(t, "Share of same-person pairs found, with wrong matches kept to:");
    let _ = writeln!(t, "matcher | 1 in 10,000 (level) | 1 in 1,000 (level) | 1 in 100 (level) | ms per face on this computer");
    for (m, matcher) in matchers.iter().enumerate() {
        let p = &prints[m];
        let same: Vec<f32> = same_pairs.iter().map(|(a, b)| dot(&p[*a], &p[*b])).collect();
        let different: Vec<f32> = different_pairs.iter().map(|(a, b)| dot(&p[*a], &p[*b])).collect();
        let cols: Vec<String> = [10_000, 1_000, 100]
            .iter()
            .map(|n| {
                let (level, found) = found_at(&same, &different, *n);
                format!("{:.1}% ({level:.3})", found * 100.0)
            })
            .collect();
        let ms = matcher.took.as_secs_f64() * 1000.0 / matcher.runs.max(1) as f64;
        let _ = writeln!(t, "{} | {} | {:.1}", matcher.name, cols.join(" | "), ms);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_share_is_measured_at_the_allowed_mistakes() {
        let different: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let same = [0.2, 0.9905, 0.995, 0.999];
        // One in 100 of 1,000 passing: the 10 highest, 0.990 to 0.999, so the level is above 0.989.
        let (level, found) = found_at(&same, &different, 100);
        assert!((level - 0.990).abs() < 1e-3, "{level}");
        assert_eq!(found, 0.75);
    }

    #[test]
    fn mirrored_planes_are_read_right_to_left() {
        let mut face = RgbImage::new(112, 112);
        face.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        let plain = planes(&face, Input::Plain, false);
        let mirror = planes(&face, Input::Centred, true);
        assert_eq!((plain[0], plain[111]), (255.0, 0.0));
        assert_eq!((mirror[0], mirror[111]), (-1.0, 1.0));
    }

    #[test]
    fn boxes_overlap_as_shares() {
        assert!((overlap([0.0, 0.0, 0.2, 0.2], [0.1, 0.0, 0.2, 0.2]) - 1.0 / 3.0).abs() < 1e-5);
        assert_eq!(overlap([0.0, 0.0, 0.2, 0.2], [0.5, 0.0, 0.2, 0.2]), 0.0);
    }
}
