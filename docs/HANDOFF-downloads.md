# Handoff: Ultimate Notch downloads (for Antigravity or any next agent)

Date: 2026-12-03. Written by the Claude Code session that rebuilt the downloads feature.

## The project

- **Ultimate Notch by Durjoy**: a rebranded Quiera fork (GPL-3.0), a Tauri 2 Windows "dynamic island" at the top of the screen.
- Repo: `J:\DEV\projects\Notch For QC UPgrade\quiera-island`, branch `feat/companion`, pushed to `github.com/shoiebdurjoy/ultimatenotch` `main` with `git push ultimate feat/companion:main`.
- Other agents share this checkout (Dock in `src/dock` + `src-tauri/src/dock.rs`, Settings, Phone deck). **Commit only your own files**; never reset, stash or switch branches. Shared files (`lib.rs`, `src/i18n/*.ts`, `Cargo.toml`) often hold others' uncommitted edits: stage only your hunks.
- The owner wants Apple-level polish, low CPU, nothing removed without asking, and checks plus screenshots before every install.

## Build, test, install

```powershell
# Toolchain first (Git Bash): source "/j/DEV/projects/Notch For QC UPgrade/.tools/env.sh"
pnpm test
pnpm exec tsc --noEmit
cd src-tauri; cargo clippy --all-targets -- -D warnings; cargo test --lib
pnpm tauri build --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

Install (it must run outside any sandbox so it lands in the real AppData):

```powershell
Get-Process quiera -ErrorAction SilentlyContinue | Stop-Process -Force
Copy-Item "src-tauri\target\release\bundle\nsis\Ultimate Notch_0.1.6_x64-setup.exe" C:\UNSetup\setup.exe -Force
schtasks /Create /TN UltimateNotchInstall /TR "C:\UNSetup\setup.exe /S" /SC ONCE /ST 23:59 /F
schtasks /Run /TN UltimateNotchInstall
# then launch: schtasks /Create /TN UltimateNotchRun /TR "C:\UNSetup\run.cmd" /SC ONCE /ST 23:59 /F ; schtasks /Run /TN UltimateNotchRun
```

**Always verify the install**: the silent installer sometimes leaves the old exe in place while the app is running. Check that `%LOCALAPPDATA%\Ultimate Notch\quiera.exe` contains a string from your change, for example `UltimateNotch/0.1.6`.

## What is done (commits 7687fa5, b071954 on main)

Files: `src-tauri/src/downloads.rs` (engine), `src/modules/downloads/DownloadsView.tsx` + `downloads.css` (UI), `src/ipc/downloads.ts`, the downloads listener in `src/island/Island.tsx`, the strings in `src/i18n/en.ts`/`fr.ts`, the command registration in `src-tauri/src/lib.rs`, and `docs/downloads-roadmap.md` (IDM feature map and plan).

- **Reliability for 100 GB+**: each request has a 60 s window and then asks again from the byte reached (HTTP Range), with backoff of 1 to 30 s. Ten tries without a byte fail a connection, then up to 3 rounds retry. Replies must start at the requested byte (`range_starts_at`). Files are preallocated sparse, so Windows never zero-fills. Positions are saved one chunk back (`durable`), so a resume never leaves a hole. Each job has one worker (`Job.running`), and the scheduler and `save()` are serialized. `save()` is synced and atomic, and an unreadable list is kept as `downloads.json.bad`.
- **Resume** survives errors and restarts: `reconcile()` keeps the saved ranges when they still fit, and an odd probe no longer discards progress. Headers (cookies) are saved for resume, but are never sent to the UI and never follow a redirect to another host (`resolve()` follows redirects by hand).
- **IDM-style confirmation**: new downloads arrive `pending`. A card shows name, size, folder picker, category and free space, with Cancel / Later / Start, and the island opens on it.
- **Folders**: the default is the largest fixed drive other than C: (now `J:\Downloads`), with category folders (Compressed, Video, Music, Programs, Documents). The ⚙ panel holds the folder, "ask first", "sort by category" and a speed limit. Settings live in `%APPDATA%\app.quiera\downloads-config.json`.
- **Free-space check** counts other active downloads on the same drive.
- **Expired links refresh automatically**: a failed (403/404) download with the same name and size takes over the new link from the browser.
- **Honest user agent** `UltimateNotch/<version>`: CDNs with bot protection (Hetzner) hang up on a fake Chrome agent. The browser's real agent is still used for extension downloads.
- A stalled download shows "server not answering, retrying…" instead of an absurd time left.
- **Tests**: a flaky local server with 8 connections merges byte-exact, and pause → restart → resume works. There are also unit tests for range, resume, limit, part names and categories. Ignored live tests: `probe_live`, `big_live` (a real 1 GB: 3.6 MB/s over 8 connections against 1.8 MB/s on one), `live_segmented...`.

Known: `proof.ovh.net` blocks this PC's IP, so use `https://fsn1-speed.hetzner.com/10GB.bin` or `1GB.bin` for testing. Send a test download through the extension's bridge:
`curl -X POST http://127.0.0.1:47123/add -H "X-Ultimate-Notch: 1" -H "Content-Type: application/json" --data '{"url":"https://fsn1-speed.hetzner.com/10GB.bin"}'`

## Next step 1 (in progress, not applied): Ethernet + Wi-Fi together

The owner has both Ethernet (metric 25) and Wi-Fi (metric 45) connected. Goal: spread one download's connections over both links. It only adds speed if the links reach the internet by different routes; measure first.

Plan (verified against ureq 3.5 source in `.tools/cargo/registry/.../ureq-3.5.0`):

1. `Cargo.toml`: add `socket2 = "0.6"` (already in Cargo.lock).
2. In `downloads.rs`: split `agent()` into `agent_config()` + `agent_via(link: Option<Ipv4Addr>)`. For `Some(ip)` use
   `ureq::Agent::with_parts(agent_config(), links::Bound(ip).chain(RustlsConnector::default()), DefaultResolver::default())`
   (`ureq::unversioned::transport::{Connector, RustlsConnector}`, `ureq::unversioned::resolver::DefaultResolver`).
3. `mod links { pub struct Bound(pub Ipv4Addr); impl<In: Transport> Connector<In> for Bound { type Out = Either<In, TcpTransport>; ... } }`: for each IPv4 in `details.addrs`, build a `socket2::Socket`, `bind((ip, 0))`, `connect_timeout(15 s)`, convert it to `TcpStream`, then `TcpTransport::new(stream, LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size()))`. Return `Either::A(chained)` when `chained` is Some. (`shutdown_handle` is crate-private, so skip registering it.)
4. `network_links()`: `crate::platform::lan_addresses()` already returns the IPv4 of up, physical Ethernet/Wi-Fi adapters with a gateway (`src-tauri/src/platform/windows/network.rs`). Use them when there are 2 or more and `Config.links` (new bool, default true) is on, else `vec![None]`.
5. `connection(..., link)` uses `agent_via(link)`. In `run_ranged`, connection `i` takes `links[i % links.len()]`.
6. Add a "Use every network link" checkbox in `SettingsPanel` and `links: boolean` in `DownloadsConfig` (TS).
7. Add the ignored test `links_live`: download 12 s over each link alone and print MB/s, so you can see whether Wi-Fi brings its own speed. If Wi-Fi shares the same router and plan, the gain will be about zero. Say so to the owner honestly.

Write long edits with a script file (Python in a scratch folder), not a giant bash heredoc: the shell wrapper here breaks on long heredocs.

## Next steps after that (from docs/downloads-roadmap.md, in priority order)

1. **SHA-256 integrity** of finished files (shown on the row; compare with a given hash).
2. **Adaptive connections**: grow while speed rises, shrink on 429/503, remember per host.
3. **Scheduler**: start/stop times, pause while a game is in front (the island knows), shut down or sleep when done.
4. **Queues** with their own limits (now: 3 at once, fixed).
5. **Batch downloads** (`file{001-120}.jpg`), **clipboard link capture**, **site grabber**.
6. **Antivirus scan when done** (`MpCmdRun -Scan -ScanType 3 -File`), **auto-extract** archives.
7. **Mirrors / multi-source** for one file; **cloud-drive links** (Drive, Dropbox, OneDrive, MEGA) turned into direct links.

## Loose ends

- `browser-extension/background.js` has an uncommitted change by another session (it ignores Chrome's download history replay at startup). Leave it to its owner.
- With another agent's activity shown in the island, a pending download does not pop the island open by itself: hover the notch and open the ↓ tab. Better: a dedicated peek for "download waiting for you".
- One Rust test failed once under heavy load, then passed three runs in a row; which one is unknown. Watch for flakiness.
