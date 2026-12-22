# Send to phone and Save to a folder: results

Measured on 22 December 2026 on the development Mac (Apple silicon), release build, with the
app's own measuring (`MF_MEASURE=1`). The Mac was busy with other work at the time (load ~20).

## Speed

| Check | Result | Target |
|---|---|---|
| Send panel, from the click to the counts | 26 ms | 200 ms |
| Longest pause of the display thread while counting, showing the code and sending | 19 ms | 50 ms |
| Pauses over 50 ms while sending | 0 in 33 s | 0 |
| Memory while sending, helpers included | 197 MB | 300 MB |
| 50 files of 5 MB (250 MB), Full quality, to a stand-in phone | 4.5 s | 60 s |

The stand-in phone was `curl` on the same Mac, fetching every piece through the Mac's own Wi-Fi
address. This measures Basira's side only (reading, locking and serving). On real Wi-Fi the
network decides: ordinary office Wi-Fi gives 5 to 20 MB/s to a phone, so 250 MB should take
15 to 50 seconds. **To be confirmed on a real phone.**

## Network

With `lsof` on the Mac: no listening port before **Show QR code**, one port on the Wi-Fi's
private address while the code is shown, none after **Stop sending**. The QR code on the screen
was read back by macOS's own QR reader as the link.

## Not done here

- **Real phones** (iPhone Safari, Android Chrome): see `send-trial.md` for the checklist.
- **The slowed Linux machine and the Linux test run:** not run this time.
- **Windows:** the package was not built here (its build tools are not on this Mac). On one
  Windows PC, the user should check that the firewall question appears the first time, that
  "Allow on private networks" lets the phone connect, and what a managed PC does.
