# Downloads: IDM feature map and the plan to go past it

Ultimate Notch's download manager, set against Internet Download Manager
(IDM) feature by feature, then what would make it far better than IDM.

Status: ✅ done · 🟡 partial · ⬜ planned

## 1. IDM parity

| IDM feature | Ultimate Notch | Notes |
|---|---|---|
| Dynamic segmentation (up to 32 connections, idle ones take half of the largest range left) | ✅ | `steal()`; 1–16 connections; positioned writes, no merge step |
| Resume after pause, error, crash or reboot | ✅ | ranges saved every 2 s; `reconcile()` keeps them only when they still fit the file |
| Automatic retry on dropped or stalled connections | ✅ | per-request 60 s window, Range resume from the byte reached, backoff 1→30 s, 10 tries without a byte, then 3 rounds |
| "Refresh download address" for expired links | ✅ automatic | the browser's new link for the same name and size takes over the failed or paused download |
| Download confirmation dialog (name, folder, category, size; Start / Later / Cancel) | ✅ | card in the island's Downloads tab; the island opens on it |
| Categories with their own folders (Compressed, Video, Music, Programs, Documents) | ✅ | default folder off C: (largest fixed drive) and category subfolders, both settable |
| Free-space check before starting | ✅ | at confirmation and at every start or resume |
| Browser integration (catch downloads) | ✅ | Chrome/Edge extension; cookies only to their own site over HTTPS |
| Video grabber on pages | ✅ | page links + HLS streams + yt-dlp for sites it knows |
| Queue (several at once, rest wait) | 🟡 | 3 at once, fixed; IDM has named queues with their own limits |
| Speed limiter | ⬜ | global and per download |
| Scheduler (start/stop at times, shut down or sleep when done) | ⬜ | |
| Batch downloads (`file{001-120}.jpg`) | ⬜ | |
| Clipboard link capture | ⬜ | the island already watches the clipboard |
| Site grabber (spider a site for files) | ⬜ | |
| Proxy / SOCKS, server logins (Basic/NTLM) | ⬜ | |
| Antivirus scan when done | ⬜ | Windows Defender `MpCmdRun -Scan -File` |
| FTP | ⬜ | low priority |
| Export / import download lists | ⬜ | |
| Sounds when done or failed | 🟡 | the notch peek says "download done" |

## 2. Past IDM: what the notch makes possible

Ordered by value to the user (reliability first, then speed, then delight).

1. **Integrity proof.** SHA-256 of every finished file, shown on the row, checked against a hash the page or the user gives; a range that fails is fetched again instead of the whole file.
2. **Adaptive connections.** Start with 4, add connections while total speed grows, drop them when the server throttles (429/503) or speed stops rising; remember the best count per host.
3. **Mirror and multi-source downloads.** The same file from several links (mirrors, CDN edges) at once, each range from the fastest source; a dead mirror never stops the download.
4. **Smart scheduler tied to the PC.** Pause when a game is in front (the island knows), on metered Wi-Fi or on battery; carry on when idle; finish before a chosen time by setting speed.
5. **Live notch progress.** A compact ring with speed and time left in the closed notch; tap to pause, drag a file out of the notch when done.
6. **Phone control.** The phone deck already lists downloads; add, pause and resume from the phone, and a push when a big one finishes.
7. **Auto-extract and tidy.** Unpack archives when done (7-Zip), delete the archive on success if asked, open the folder.
8. **Duplicate guard.** Spot the same file already on disk (name + size, then hash) before downloading it again.
9. **Bandwidth fairness.** Downloads yield to calls, streams and games automatically (per-process traffic is visible to the app).
10. **Every network link at once.** With Ethernet and Wi-Fi both connected, bind some connections to each adapter so one download adds both speeds together (IDM uses one route).
11. **Cloud-drive aware.** Google Drive, Dropbox, OneDrive and MEGA links turned into direct links, large-file warnings handled, folder links downloaded whole.

## 3. Next steps

The next pass should take items 1, 2, the speed limiter and the scheduler:
they make 100 GB+ downloads safer and calmer, and need no new UI surface
beyond the row and the settings panel.
