# Basira: how to use

This is the first working version. It finds and shows your photos, videos and documents
by date and by name. Basira never uses the internet. It talks to a phone only while you show a QR code.

## Start

1. Unzip `Basira.zip` anywhere, for example on the Desktop.
2. Open the folder and double-click **Basira.exe**.
3. Windows may say it protected your PC, because the app is new and not signed yet.
   Click **More info**, then **Run anyway**.

## Create your password

The first time, the app asks you to choose a password (at least 8 letters) and to type it twice.
The app keeps everything it learns about your files locked with this password.

**The password cannot be recovered.** If you forget it, the app has to start again from nothing.
Your own files are never changed or harmed, only the app's list of them. Write the password
down and keep it somewhere safe.

## Add a folder

1. Click **Add folder** at the top right and choose a folder or a whole drive, inside the PC or external.
2. The app starts at once. You can use it while it works:
   - first it lists the files (a few minutes even for very large drives),
   - then it reads the dates inside the photos,
   - then it makes small previews.
   The bottom line shows how far it has come. **Pause** stops it for a while.
   It always works quietly in the background so the PC stays fast.
3. When an external drive is unplugged, its files stay in the list, marked as offline.
   Plug it in again and the app notices.

## Browse

- The **Library** shows your files as closed rows, one per event folder and month, newest first,
  with a few previews. Click a row to open it, and a photo to see it large.
  Use the arrow keys for the next photo and Escape to go back.
- The timeline at the bottom shows every month. Click a year to jump there.
- Videos and documents open in the program Windows normally uses for them.

## Search

Type in the search box at the top: a file name, a folder name, or part of either, in Arabic or
English. Results appear as you type. Choose **Photos**, **Videos**, **Documents** or **Other**
to see only that kind. While the app is still checking your folders, it says how much it has
checked, and **Search this folder first** moves a folder to the front of the queue.

## Faces and people

Basira can find faces in your photos, so you can look for a person. It asks once, the first time:
choose **Find faces**, or **Not now**. Everything about faces stays on this computer, locked with
your password, and nothing is sent anywhere.

Faces are found after the previews, slowly and quietly, so the computer stays usable.
The bottom line shows how far it has come.

### Find a person from a photo

1. Click **Search by photo** at the top, or drop a photo on the window.
2. If the photo has several faces, click the one you mean.
3. Basira shows every photo with that face, grouped by event:
   - **Strong match:** very likely the same person.
   - **Possible match:** perhaps the same person. Check these yourself.
   The slider at the top shows fewer, surer matches, or more, less sure ones.

### People

**People** at the top shows everyone Basira found, with the most photos first.
Click someone to see every photo they are in.

- **Basira learns from you:** each time you press **All correct** or fix wrong photos, Basira
  checks how alike your confirmed people look in your own photos, and sets how strict "Strong" and
  "Possible" are for your library. Confirming 20 to 30 people makes matching noticeably better.
- **Add a name:** click "Add a name" and type it, in Arabic or English. You can then find them by
  typing the name in the search box.
- **Wrong photos:** click **Choose photos**, choose the wrong ones, then **Not this person**
  (or **Make a new person**).
- **Not sure:** Basira asks about faces that may be this person. Answer **Yes** or **No**.
- **The same person twice:** on the People page, click **Choose several**, choose them, then
  **These are the same person**.
- **All correct:** tells Basira that every photo of this person is right, so it is never changed.
- **Undo** appears for a few seconds after every change.

Basira never changes what you corrected, even when it looks at new photos.

**Mistakes happen.** Faces that are small, turned away, in the dark, or of relatives who look alike
can be mixed up. A match is a suggestion, not proof. Check before you rely on it.

### Turn faces off, or delete them

In **Settings**, under **Faces**:

- **Find faces in my photos: on / off** stops or starts looking for faces. What was found stays.
- **Delete all face data** deletes every face, name and correction. Your photos are not changed.
  This cannot be undone.

### How long it takes

Finding faces is the slowest part. As a guide, see "Speed" in the results file that comes with
this version. Basira can be used, and photos searched, while it works.

## Send to a phone, or save to a folder

**Send** is on a person's page, an event, an open photo, search results and photo search results.
On an event, **Choose files** lets you tick only some files; on a person's page, **Choose photos**
does the same. The panel says how many files will go, and which are left out and why: files on a
drive that is not connected, files only in the cloud, and files larger than 500 MB for a phone.

- **Remove the place and camera details from photos** is on at first. Photos go without their
  place, camera and other hidden details. Videos and documents go as they are. Photos whose
  details Basira cannot remove yet, such as HEIC from iPhones, are left out; turn this off to
  send them as they are.
- **Smaller, faster** sends photos at most 2048 pixels wide, for a phone. **Full quality** sends
  them as they are (without the details, when that is on).

### Save to a folder

Choose where. Basira makes one new folder there, named after the person, event or folder, and
copies the files into it. Your originals are never moved or changed, and nothing is ever
replaced: two files with one name become `name.jpg` and `name (2).jpg`. **Stop** stops the copy;
no half file is left. The new folder is an ordinary folder, not locked with your password.
Basira remembers it, so the copies are not taken for new photos.

### Show QR code

The first time, Basira asks to allow sending to phones. You can turn it off again in **Settings**.

1. Put the phone on the **same Wi-Fi** as the computer.
2. Press **Show QR code** and scan it with the phone's camera. The phone needs no app: its
   browser opens a page with the files.
3. On the phone, tap a file to see it large, then press and hold a photo to save it to the
   gallery, or press **Save**. **Save all** gives one ZIP file.

Only the first phone that opens the code can use it. The code works for 10 minutes, and stops
at once with **Stop sending**, when you close the panel, lock Basira or close it. Everything is
locked on the way, and only the chosen files can be reached.

**If the phone cannot connect:**

- The phone must be on the same Wi-Fi. Guest and public Wi-Fi often keep devices apart.
- Then use the computer's own hotspot: on Windows, **Settings**, **Network**, **Mobile hotspot**,
  turn it on, connect the phone to it, and press **Try another connection**. This is also the
  safest way, with only the phone on it.
- **Windows firewall:** the first time, Windows may ask whether Basira may use the network.
  Allow it on **private networks**. On some managed computers an administrator must allow it once.

**Once a file is on a phone, Basira cannot protect it or delete it.** The phone's own lock is
all that protects it from then on.

## Lock

**Lock** at the top closes the library. The password opens it again.

## Not in this version yet

- Search for text inside photos and documents.
- Same place and similar pictures from an uploaded photo.
- Finding and removing duplicate files (for example copies left on the Desktop).
- Video previews: videos show as a plain tile for now.
- Faces in videos, and in iPhone photos saved as HEIC.
- Arabic menus: the buttons are in English for now; Arabic names and searches already work.

These come in the next versions.
