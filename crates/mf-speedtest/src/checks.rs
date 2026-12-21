//! Tests without a window: making the library, searching it, and running the AI.

use crate::{fake, measure, ms, report::Report, threads, Outcome, FACES, FILES};
use image::imageops::{resize, FilterType};
use image::RgbImage;
use mf_core::engine::Engine;
use mf_core::faces::FaceIndex;
use mf_core::library::{KindFilter, Library};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const PREVIEWS: usize = 2_000;

pub fn prepare(data: &Path) -> Outcome {
    let db = data.join("library.db");
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(data.join(format!("library.db{end}")));
    }
    let start = Instant::now();
    let mut lib = Library::create(&db, crate::PASSWORD)?;
    lib.add_root(Path::new("/fake"), None)?;
    let files: Vec<_> = fake::files(FILES).collect();
    for batch in files.chunks(10_000) {
        lib.upsert(batch)?;
    }
    drop(lib);
    println!("  {FILES} files added in {:.1} s", start.elapsed().as_secs_f64());
    fake::previews(data, PREVIEWS, 1)?;
    fake::save_jpeg(&data.join("photo.jpg"), 4000, 3000, &mut fake::Rng::new(4))?;
    // The app sorts faces into groups in the background after a scan and keeps them on disk.
    let start = Instant::now();
    let mut faces = fake::faces(FACES);
    faces.organise(1024, std::thread::available_parallelism().map_or(1, |n| n.get()));
    faces.save(&data.join("faces.bin"))?;
    println!("  {FACES} faces sorted into groups in {:.1} s", start.elapsed().as_secs_f64());
    std::fs::write(data.join("ready"), "")?;
    Ok(())
}

fn slowest(n: u64, mut run: impl FnMut(u64) -> Outcome) -> Result<Duration, Box<dyn std::error::Error>> {
    let mut worst = Duration::ZERO;
    for i in 0..n {
        let start = Instant::now();
        run(i)?;
        worst = worst.max(start.elapsed());
    }
    Ok(worst)
}

pub fn search(data: &Path, report: &mut Report) -> Outcome {
    // The app does this in the background after opening, long before anyone types.
    let start = Instant::now();
    mf_core::library::warm_up(&data.join("library.db"))?;
    report.add(measure("Getting search ready after opening", ms(start.elapsed()), "ms", None));
    let lib = Library::open(&data.join("library.db"), crate::PASSWORD)?;
    let mut r = fake::Rng::new(5);
    // Typing starts with very short, very common beginnings, so those are included on purpose.
    let names = ["i", "img", "IMG_0123", "شهادة", "تف", "img_499999", "2019 vehicle", "صورة جماعية", "nothing here"];
    let texts = ["c", "certificate", "الإسعافات", "building 3", "maintenance record", "برنامج", "4521", "safety inst"];
    let mut found = 0;
    let mut add = |name: &str, d: Duration| report.add(measure(name, ms(d), "ms", Some(200.0)));
    add("Search by name, slowest of 200", slowest(200, |i| {
        found += lib.search(names[i as usize % names.len()], KindFilter::All, 100)?.len();
        Ok(())
    })?);
    add("Search text inside photos, slowest of 200", slowest(200, |i| {
        found += lib.search(texts[i as usize % texts.len()], KindFilter::All, 100)?.len();
        Ok(())
    })?);
    add("Search by date, slowest of 200", slowest(200, |_| {
        let from = 1_199_145_600 + r.below(590_000_000) as i64;
        found += lib.between(from, from + 2_600_000, KindFilter::All, 100)?.len();
        Ok(())
    })?);
    let start = Instant::now();
    let faces = FaceIndex::load(&data.join("faces.bin"))?;
    let loading = start.elapsed();
    add("Search 1 million faces, slowest of 200", slowest(200, |_| {
        // No lower limit, so every search does the full work and returns 100.
        found += faces.search(&fake::face_of_someone(FACES, &mut r), 100, threads(), -1.0).len();
        Ok(())
    })?);
    report.add(measure("Loading 1 million faces from disk", ms(loading), "ms", None));
    if found < 30_000 {
        return Err(format!("The searches found too little ({found}), so the timing means nothing").into());
    }
    Ok(())
}

/// Blue, green and red planes, 0 to 255, as the face detector expects. The matcher takes red
/// first, but its speed is the same.
fn planes(img: &RgbImage) -> Vec<f32> {
    (0..3).rev().flat_map(|c| img.pixels().map(move |p| p[c] as f32)).collect()
}

pub fn ai(home: &Path, data: &Path, report: &mut Report) -> Outcome {
    let (system, library) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", _) => ("mac", "libonnxruntime.dylib"),
        ("windows", _) => ("windows", "onnxruntime.dll"),
        (_, "aarch64") => ("linux-arm", "libonnxruntime.so"),
        _ => ("linux-x64", "libonnxruntime.so"),
    };
    let models = home.join("vendor/models");
    // Full path, because Windows searches elsewhere for a bare library name.
    let runtime = std::path::absolute(home.join("vendor/runtime").join(system).join(library))?;
    let faces = FaceIndex::load(&data.join("faces.bin"))?;
    let start = Instant::now();
    let mut engine = Engine::load(&runtime, &models, threads())?;
    report.add(measure("Loading the face AI", ms(start.elapsed()), "ms", None));

    let start = Instant::now();
    // A search looks for faces once, at 640 pixels, so the photo is opened only that large.
    let photo = mf_core::picture::open_for_ai(&data.join("photo.jpg"), 640)?;
    let decode = start.elapsed();
    let small = resize(&photo, 640, 640, FilterType::Triangle);
    let shrink = start.elapsed() - decode;
    engine.detect_raw(&planes(&small), 640, 640)?;
    let detect = start.elapsed() - decode - shrink;
    let before = Instant::now();
    let print = engine.embed(&planes(&resize(&small, 112, 112, FilterType::Triangle)))?;
    let embed = before.elapsed();
    if faces.search(&print, 100, threads(), -1.0).len() != 100 {
        return Err("The uploaded photo search returned nothing".into());
    }
    report.add(measure("Search with an uploaded 12 MP photo", ms(start.elapsed()), "ms", Some(2000.0)));

    // Scanning also looks again at 1024 pixels, to find small faces in group photos.
    let start = Instant::now();
    let photo = mf_core::picture::open_for_ai(&data.join("photo.jpg"), 1024)?;
    engine.detect_raw(&planes(&resize(&photo, 1024, 1024, FilterType::Triangle)), 1024, 1024)?;
    let small_faces = start.elapsed();
    report.add(measure("Looking for small faces (scanning only)", ms(small_faces), "ms", None));

    let mut per_photo = decode + shrink + detect + small_faces + embed * 2;
    for (name, file, shape, counts) in [
        ("Looking for text in a photo", "text_detect.onnx", [1, 3, 640, 640], true),
        ("Reading one line of English", "text_english.onnx", [1, 3, 48, 320], false),
        ("Reading one line of Arabic", "text_arabic.onnx", [1, 3, 48, 320], false),
        ("Place and similar picture fingerprint", "place.onnx", [1, 3, 224, 224], true),
    ] {
        let took = engine.time_model(&models.join(file), &shape)?;
        report.add(measure(name, ms(took), "ms", None));
        if counts {
            per_photo += took;
        }
    }
    report.add(measure("Opening and shrinking a 12 MP photo", ms(decode + shrink), "ms", None));
    report.add(measure("First scan, all AI, 2 faces per photo", 3600.0 / per_photo.as_secs_f64(), "photos per hour", None));
    Ok(())
}

/// Makes 500,000 empty files in 500 folders (once), then times listing them into a new library.
pub fn scan_test(folder: &Path, report: &mut Report) -> Outcome {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    let ready = folder.join(".ready");
    if !ready.exists() {
        println!("  Making 500,000 empty files in 500 folders. This happens once.");
        for f in 0..500 {
            let dir = folder.join(format!("Event {f:03}"));
            std::fs::create_dir_all(&dir)?;
            for i in 0..1000 {
                std::fs::File::create(dir.join(format!("IMG_{i:04}.jpg")))?;
            }
        }
        std::fs::write(&ready, "")?;
    }
    let dir = tempdir_in(folder.parent().unwrap_or(folder))?;
    let mut lib = Library::create(&dir.join("library.db"), crate::PASSWORD)?;
    let root = lib.add_root(folder, mf_core::drives::volume_id(folder))?;

    let (peak, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let watcher = {
        let (peak, stop) = (peak.clone(), stop.clone());
        std::thread::spawn(move || {
            let me = sysinfo::get_current_pid().expect("own process id");
            let mut system = sysinfo::System::new().expect("this computer's details");
            while !stop.load(Ordering::Relaxed) {
                system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[me]), false);
                if let Some(p) = system.process(me) {
                    peak.fetch_max(p.memory(), Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    };
    let start = Instant::now();
    let listed = mf_core::scan::list(&mut lib, root, &AtomicBool::new(false), &|_| {})?;
    let took = start.elapsed();
    stop.store(true, Ordering::Relaxed);
    let _ = watcher.join();
    drop(lib);
    let _ = std::fs::remove_dir_all(&dir);
    report.fact("Files listed", listed.added);
    report.add(measure("Listing 500,000 files", took.as_secs_f64(), "s", Some(300.0)));
    report.add(measure("Most memory used while listing", peak.load(Ordering::Relaxed) as f64 / 1e6, "MB", Some(700.0)));
    Ok(())
}

/// Puts 1 million made-up faces into an encrypted library (once), then times what the app does
/// with them: loading, sorting, searching.
pub fn face_load(data: &Path, report: &mut Report) -> Outcome {
    use mf_core::face_store::FaceStore;
    let db = data.join("faces-library.db");
    if !db.exists() {
        let part = data.join("faces-library-part.db");
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(data.join(format!("faces-library-part.db{end}")));
        }
        let start = Instant::now();
        let mut lib = Library::create(&part, crate::PASSWORD)?;
        lib.add_root(Path::new("/fake"), None)?;
        let files: Vec<_> = fake::files(FACES / 1_000).collect();
        let keys = lib.upsert(&files)?;
        let mut r = fake::Rng::new(9);
        for key in keys {
            let faces: Vec<_> = (0..1_000).map(|_| fake::found_face(&mut r, FACES)).collect();
            lib.put_faces(key, None, &faces)?;
        }
        drop(lib);
        std::fs::rename(&part, &db)?;
        println!("  {FACES} faces saved in {:.1} s", start.elapsed().as_secs_f64());
    }
    let mut lib = Library::open(&db, crate::PASSWORD)?;
    let start = Instant::now();
    let store = FaceStore::load(&lib)?;
    report.add(measure("Loading 1 million faces from the encrypted library", ms(start.elapsed()), "ms", Some(5000.0)));
    report.add(measure("Memory for them", store.bytes() as f64 / 1e6, "MB", Some(160.0)));
    let start = Instant::now();
    if store.organise_if_needed(&mut lib)? {
        report.add(measure("Sorting them and saving it, 1 thread", start.elapsed().as_secs_f64(), "s", None));
    }
    let mut r = fake::Rng::new(5);
    let took = slowest(200, |_| {
        let face = mf_core::faces::pack(&fake::face_of_someone(FACES, &mut r)).ok_or("empty face")?;
        store.near(&face, 5_000, 2, 0.363);
        Ok(())
    })?;
    report.add(measure("Search 1 million faces for up to 5,000, slowest of 200", ms(took), "ms", Some(200.0)));
    Ok(())
}

/// Makes `library.db` in `dir`: every photo has two or three faces, and the first person is in
/// 20,000 of them.
pub fn people_library(dir: &Path) -> Outcome {
    use mf_core::people::Edit;
    const PEOPLE: usize = 2_000;
    const BUSIEST: usize = 20_000;
    let start = Instant::now();
    let mut lib = Library::create(&dir.join("library.db"), crate::PASSWORD)?;
    lib.add_root(Path::new("/fake"), None)?;
    let files: Vec<_> = fake::files(FILES).collect();
    let mut photos = Vec::new();
    for batch in files.chunks(10_000) {
        let keys = lib.upsert(batch)?;
        photos.extend(batch.iter().zip(keys).filter(|(f, _)| f.kind == mf_core::library::Kind::Photo).map(|(_, k)| k));
    }
    let mut r = fake::Rng::new(11);
    let mut of = vec![Vec::new(); PEOPLE];
    let small = std::fs::read(dir.join("preview.jpg"))?;
    for (i, key) in photos.iter().enumerate() {
        let mut who = vec![1 + r.below(PEOPLE as u64 - 1) as usize; 2 + i % 2];
        for w in &mut who[1..] {
            *w = 1 + r.below(PEOPLE as u64 - 1) as usize;
        }
        if i % (photos.len() / BUSIEST) == 0 && of[0].len() < BUSIEST {
            who[0] = 0;
        }
        let faces: Vec<_> = who.iter().map(|w| fake::face_of(*w, &mut r)).collect();
        for (w, id) in who.iter().zip(lib.put_faces(*key, None, &faces)?) {
            of[*w].push(id);
        }
    }
    println!("  {} faces saved after {:.0} s", of.iter().map(Vec::len).sum::<usize>(), start.elapsed().as_secs_f64());
    for (p, faces) in of.into_iter().enumerate() {
        if let Some(id) = lib.edit(&Edit::NewPerson(faces))? {
            lib.edit(&Edit::Name(id, format!("Person {p:04}")))?;
        }
    }
    for batch in photos.chunks(10_000) {
        lib.put_previews(&batch.iter().map(|k| (*k, small.clone())).collect::<Vec<_>>(), &[], &[])?;
    }
    lib.set_faces_on(true)?;
    let store = mf_core::face_store::FaceStore::load(&lib)?;
    store.organise_if_needed(&mut lib)?;
    println!("  Ready after {:.0} s", start.elapsed().as_secs_f64());
    Ok(())
}

fn tempdir_in(parent: &Path) -> std::io::Result<PathBuf> {
    let dir = parent.join(format!("scan-test-library-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
