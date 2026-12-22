# Send to phone: trial on real phones

Date: 2026-12-22. Status: **not tried on real phones yet.** The user was away; the trial waits for them.

## What was checked without phones

- The phone page unlocks exactly what Basira locks: a test runs the page's own script in Node on
  pieces locked by the Rust code (list, preview, a 1 MiB piece, the last possible piece), and a
  moved piece is refused (`crates/mf-send/tests/page.rs`).
- In the built-in browser at phone width (375 px), with the NASA photos and `send-trial --local`:
  the page opened, the previews showed, a tapped photo opened large and unlocked, and a file named
  `<img src=x onerror=alert(1)>.txt` showed as plain text. No page errors and no blocked loads.

## The largest file

Set to **500 MB**, the size the plan expected (`MOST_BYTES` in `crates/mf-app/src/send_page.rs`
and `TOO_LARGE` in `crates/mf-send/phone/page.js`). Lower both if a phone fails below it.

## What the user must try (one iPhone with Safari, one Android phone with Chrome)

1. On the Mac, in the Basira folder: `cargo run --release -p mf-send --bin send-trial -- FOLDER --videos`,
   with FOLDER holding about 20 ordinary photos (not private ones). A QR code shows in the Terminal.
2. Put the phone on the same Wi-Fi. Scan the code with the phone's camera and open the link.
3. Tap one photo. Press and hold it, and choose "Save to Photos" (iPhone) or "Download image"
   (Android). Check that it is in the gallery.
4. Press **Save all**. Check that one ZIP file arrives in Files (iPhone) or Downloads (Android),
   and that it opens with 20 photos.
5. Tap each made-up video (50, 200, 500 and 1,000 MB) and press **Save**. Write down which ones
   arrive and which fail or make the page reload.
6. Lock the phone for one minute in the middle of a video, unlock, and see if it goes on.
7. Write down the phone model, its system version, and what happened at each step.

**Decide afterwards:** the largest file is the biggest video that worked on both phones. If photos
cannot be saved to the gallery, or the 200 MB video fails, stop and ask the user to choose between
sending over the computer's own hotspot without the extra encryption, or the folder only for
large files.
