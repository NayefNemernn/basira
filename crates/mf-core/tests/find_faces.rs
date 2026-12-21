//! Needs the files from tools/fetch.sh. The photos are NASA pictures of astronauts.
use image::{Rgb, RgbImage};
use mf_core::engine::{Engine, Face, Look};
use std::path::{Path, PathBuf};

fn vendor() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor") }
fn engine() -> Engine {
    let (sys, file) = if cfg!(target_os = "macos") { ("mac", "libonnxruntime.dylib") }
        else if cfg!(windows) { ("windows", "onnxruntime.dll") }
        else if cfg!(target_arch = "aarch64") { ("linux-arm", "libonnxruntime.so") }
        else { ("linux-x64", "libonnxruntime.so") };
    Engine::load(&vendor().join("runtime").join(sys).join(file), &vendor().join("models"), 1).unwrap()
}
fn photo(name: &str) -> RgbImage { image::open(vendor().join("test-faces").join(name)).unwrap().into_rgb8() }
fn cos(a: &[f32], b: &[f32]) -> f32 {
    let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| p * q).sum::<f32>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
}
fn one_face(e: &mut Engine, img: &RgbImage) -> Face {
    let faces = e.find_faces(img, Look::Twice).unwrap();
    assert_eq!(faces.len(), 1, "{faces:?}");
    faces[0].clone()
}
fn print(e: &mut Engine, img: &RgbImage) -> [f32; 128] {
    let f = one_face(e, img);
    e.fingerprint(img, &f).unwrap()
}

#[test]
fn finds_the_face_in_a_portrait() {
    let mut e = engine();
    for look in [Look::Once, Look::Twice] {
        let faces = e.find_faces(&photo("a1.jpg"), look).unwrap();
        assert_eq!(faces.len(), 1);
        let f = &faces[0];
        for eye in &f.points[..2] {
            assert!(eye[0] > f.x && eye[0] < f.x + f.w && eye[1] > f.y && eye[1] < f.y + f.h);
            assert!(eye[1] < f.points[2][1], "eyes above the nose");
        }
        assert!(f.score >= 0.7);
    }
}
#[test]
fn finds_everyone_in_a_crew_photo() {
    let faces = engine().find_faces(&photo("crew.jpg"), Look::Twice).unwrap();
    assert_eq!(faces.len(), 7, "{faces:?}");
    assert!(faces.windows(2).all(|p| p[0].w * p[0].h >= p[1].w * p[1].h), "largest first");
}
#[test]
fn blank_picture_has_no_faces() {
    let mut e = engine();
    for v in [0, 255] {
        assert!(e.find_faces(&RgbImage::from_pixel(640, 480, Rgb([v; 3])), Look::Twice).unwrap().is_empty());
    }
    assert!(e.find_faces(&RgbImage::new(1, 1), Look::Twice).unwrap().is_empty());
}
#[test]
fn wide_picture_keeps_positions() {
    let mut e = engine();
    let small = image::imageops::thumbnail(&photo("a1.jpg"), 480, 600);
    let alone = one_face(&mut e, &small);
    let mut wide = RgbImage::from_pixel(3000, 600, Rgb([90; 3]));
    image::imageops::replace(&mut wide, &small, 2520, 0);
    let f = one_face(&mut e, &wide);
    let (cx, cy) = ((f.x + f.w / 2.0) * 3000.0, (f.y + f.h / 2.0) * 600.0);
    let want = (2520.0 + (alone.x + alone.w / 2.0) * 480.0, (alone.y + alone.h / 2.0) * 600.0);
    assert!((cx - want.0).abs() < 12.0 && (cy - want.1).abs() < 12.0, "{cx},{cy} not {want:?}");
}
#[test]
fn a_face_that_fills_the_picture_is_found() {
    let mut e = engine();
    let img = photo("b1.jpg");
    let f = one_face(&mut e, &img);
    let at = |s: f32, n: u32| (s * n as f32) as u32;
    let close = image::imageops::crop_imm(&img, at(f.x, img.width()), at(f.y, img.height()), at(f.w, img.width()), at(f.h, img.height())).to_image();
    let close = image::imageops::resize(&close, 1000, 1200, image::imageops::FilterType::Triangle);
    assert_eq!(e.find_faces(&close, Look::Once).unwrap().len(), 1);
}
#[test]
fn same_person_beats_other_person() {
    let mut e = engine();
    let (a1, a2, b1) = (print(&mut e, &photo("a1.jpg")), print(&mut e, &photo("a2.jpg")), print(&mut e, &photo("b1.jpg")));
    println!("same {} other {} {}", cos(&a1, &a2), cos(&a1, &b1), cos(&a2, &b1));
    assert!(cos(&a1, &a2) > 0.363, "same person: {}", cos(&a1, &a2));
    assert!(cos(&a1, &b1) < 0.363 && cos(&a2, &b1) < 0.363, "other person: {} {}", cos(&a1, &b1), cos(&a2, &b1));
}
#[test]
fn red_and_blue_are_the_right_way() {
    let mut e = engine();
    let mut pair = |swap: bool| {
        let mut one = |n: &str| {
            let mut img = photo(n);
            let f = one_face(&mut e, &img);
            if swap { img.pixels_mut().for_each(|p| p.0.swap(0, 2)); }
            e.fingerprint(&img, &f).unwrap()
        };
        let (a, b) = (one("a1.jpg"), one("a2.jpg"));
        cos(&a, &b)
    };
    let (right, swapped) = (pair(false), pair(true));
    println!("right {right} swapped {swapped}");
    assert!(right > swapped, "right {right} swapped {swapped}");
}
