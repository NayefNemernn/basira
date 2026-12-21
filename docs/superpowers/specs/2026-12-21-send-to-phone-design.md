# Send to phone and Save to a folder: Design

Date: 2026-12-21. Status: approved by the user on 2026-12-21. Three details were settled while planning, marked [Plan].

Labels: **[User]** = the user said it. **[Call]** = our choice, open to correction. **[Test]** = unproven until tried.

## 1. What it is and why

The user finds photos in Basira and wants them on a phone straight away, by scanning a QR code. [User] It must work for anything: a person, an event, one photo, a folder, or any other files. [User] The files can also be put together in one folder. [User]

The users are military. Phones may connect to the computers by Wi-Fi. [User]

**It would be a failure if** a file reached a phone that nobody chose to send it to, an original was changed, or sending slowed Basira down.

## 2. What the user sees

A **Send** button appears in every place that shows files: [User]

| Where | What is sent |
|---|---|
| A person | Every file they appear in |
| An event | Every file in it |
| A folder | Every file in it and in its subfolders |
| One open photo, video or document | That file |
| Search results, by text or by photo | The files found |
| **Choose files**, on any of these pages | Only the files ticked |

It opens one panel:

```
Send 48 files (212 MB)

Copies:    ( ) Smaller, faster     (o) Full quality
Location:  [x] Remove the place and camera details from photos

[ Show QR code ]     [ Save to a folder ]
```

### Show QR code

```
   +-----------+     Scan with the phone's camera.
   |  QR code  |     The phone must be on the same Wi-Fi as this computer.
   +-----------+     Waiting for a phone...     9:42 left

                     [ Stop sending ]
```

- The Wi-Fi's name is not shown: Windows and Mac only give it to apps that may see the computer's location. [Plan]
- The phone needs no app. Its browser opens a page with small previews, 60 at a time, in Basira's black style. A tap opens a file large.
- On the phone, one file is saved by pressing and holding it, or with **Save**. **Save all** gives one ZIP file. A web page cannot put many photos into the phone's gallery at once. [Test]
- The panel shows "Phone connected" and how many files were sent.
- If the phone cannot connect, "Not working?" explains the usual reasons in plain words: a different Wi-Fi, a Wi-Fi that keeps devices apart, or the Windows firewall. It also explains how to use the computer's own hotspot.

### Save to a folder

- The user chooses where. Basira makes one new folder, named after the person, event or folder.
- Files are copied. Originals are never moved or changed. Nothing is ever overwritten: two files with one name become `name.jpg` and `name (2).jpg`.
- Free space is checked first. The copy can be stopped, and says how many files were copied.
- Basira remembers the copies, using the same record as "Use in a project" in the main design. They are not shown as new photos, and forgotten copies can be found and cleaned up later. [Call]
- The folder is an ordinary one, not locked with the Basira password. The panel says so.

## 3. Rules for safety

1. **Nothing listens until the user presses "Show QR code".** Sending stops after 10 minutes, on **Stop sending**, on Lock, and when Basira closes. A file already on its way when time runs out is allowed to finish. [Call]
2. **Only the chosen files can be reached.** The phone asks for file 1 to 48, never for a name or a path. Folder names are not sent.
3. **A long random secret** is in every QR code, new each time. Without it the computer answers nothing.
4. **One phone.** The first phone to open the page is the only one allowed. For another phone, show a new code.
5. **Files are locked on the way.** Everything is encrypted before it leaves the computer. The key is in a part of the QR link that phones never send over the network. Someone else on the same Wi-Fi who records the traffic gets nothing readable. [Test]
   - Limit: a skilled attacker who can already change traffic on that Wi-Fi could replace the page itself. The computer's own hotspot, with only the phone on it, is the safest way, and the app recommends it.
6. **Local network only.** Basira uses only private network addresses, never contacts the internet, and refuses to start if the computer has no private address.
7. **Place and camera details are removed** from photos unless the user turns this off. Videos and documents are sent as they are, and the panel says so when some are included. [Call] Photos that Basira cannot clean yet, such as HEIC from iPhones, are left out unless the user chooses to send them as they are. [Plan]
8. **Settings has "Allow sending to phones"**, off until the user turns it on the first time. When it is off, the network part does not start at all. [Call]

Once a file is on a phone, Basira cannot protect it or delete it. The panel says this in one line.

## 4. Special files

- **Drive not connected, or kept only in the cloud:** left out, and the panel says how many before anything is sent.
- **RAW photos:** phones cannot show most of them. A full-size JPEG is sent, and in "Full quality" the original can also be saved, unless place details are being removed. [Plan]
- **Videos:** sent as they are. "Smaller" does not shrink videos in this version.
- **Very large files:** above a limit, set after trying real phones, a file cannot go by QR code. The panel names how many, and offers "Save to a folder". Expected limit: about 500 MB for each file. [Test]
- **Large selections:** at most 2,000 files for one QR code. A folder has no such limit. [Call]

## 5. Approaches

| | Good | Bad |
|---|---|---|
| **A. A page from the computer over Wi-Fi (chosen by the user)** | No phone app. iPhone and Android. No internet | Both must be on one network. Basira gets a network part |
| B. A phone app | Smoothest saving | Two more apps to build, install and approve |
| C. Upload to a website | Works anywhere | Breaks the offline promise. Rejected |
| D. Folder and USB cable only | No network at all | Slower, and awkward with iPhone. Kept as the second button |

With A, normal web encryption (HTTPS) would make every phone show a frightening warning, because an offline computer cannot have a public certificate. So the page itself unlocks the files, as in rule 5.

## 6. How it is built

- All network code is in one new part, `mf-send`. Nothing else in Basira may open a connection, and a test checks this.
- It runs on its own low-priority threads and reads files in pieces, so the window never waits and memory stays inside the present limits.
- The QR code and the phone page are made on the computer. The page loads nothing from anywhere else.
- The promise changes from "no network code" to: **"Basira never uses the internet. It talks to a phone only while you are showing a QR code."** The main design, About page, `how-to-use.md` and `ai-files.md` are updated to say so.

## 7. How we know it works

- **Automatic tests:** wrong or missing secret gets nothing; a file outside the selection cannot be reached; a second phone is refused; time running out, Stop and Lock close the connection; recorded traffic holds no readable file, name or key; place details are gone; copies never overwrite; originals are unchanged; nothing listens before the button is pressed.
- **First step of building:** a small trial of saving photos and large videos on a real iPhone and a real Android phone. If rule 5 does not work well on them, we stop and ask the user again.
- **On Windows:** the firewall question on a team PC. Some managed PCs need an administrator to allow it once.
- **Target:** 50 full-quality photos (250 MB) on a phone within 1 minute on ordinary office Wi-Fi. [Test]

## 8. Order and what is left out

Built after the face part is finished and reviewed: first **Choose files** and **Save to a folder**, then the QR code.

Not in this version: sending from the phone to the computer, sending to several phones at once, shrinking videos, and sending over the internet.
