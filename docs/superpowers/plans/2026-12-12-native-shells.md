# Native Shells (WinUI 3 + GTK4) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Tauri shell of Lampa with a WinUI 3 app on Windows and a GTK4 app on Linux, with the features of 1.0.3 and no loss of user data.

**Architecture:** `lampa-core` (Rust) holds external players, TorrServer, settings, updates and the page command dispatcher. WinUI reaches it through a C ABI DLL, GTK links it directly. One page script makes Lampa believe it runs in NW.js; each shell supplies a small message bridge.

**Tech Stack:** Rust 2021, C# / .NET 10, Windows App SDK 2.6.5, WebView2 SDK 1.0.4314.35, gtk4 0.11.5, webkit6 0.6.1, ksni 0.3, NSIS 3, Node 22.

**Spec:** `docs/superpowers/specs/2026-12-12-native-shells-design.md`

## Global Constraints

- `ANIVOX` below means `D:\Anivox-Wraper` (read-only reference; never edit it). "Port" means copy, rename `anivox`→`lampa`, drop what the spec excludes.
- Windows page URL is exactly `http://tauri.localhost/`; WebView2 user data folder is `%LOCALAPPDATA%\com.lampa.desktop`.
- Linux page URL is exactly `http://127.0.0.1:38090/`. TorrServer listens on `127.0.0.1:8090`.
- Config dir: `%APPDATA%\com.lampa.desktop` / `$XDG_CONFIG_HOME/com.lampa.desktop`.
- Install dir `%LOCALAPPDATA%\Programs\LampaDesktop`, uninstall key `LampaDesktop`. Never run `RMDir /r` on `%LOCALAPPDATA%\Lampa`.
- Binaries: `lampa-winui.exe`, `lampa_ffi.dll`, `lampa-gtk`. Never `lampa.exe`: the old uninstaller kills that name.
- Version 1.1.0 everywhere. User-facing text and docs are Russian.
- Windows builds use `rust-lld.exe` (`.cargo/config.toml`, as in ANIVOX). Cargo runs with `--locked` in CI.
- Development runs set `LAMPA_PROFILE_DIR` (overrides the WebView2 folder) and `LAMPA_CONFIG_DIR`, so the developer's real profile is never opened. Installer tests use the product key `LampaInstallerTest`.
- `src-tauri/` keeps building until Task 12.
- Do not push, tag, publish, or run the real installer without the user's explicit yes.

## Review Focus

1. A player that exits immediately: its exit event reaches the page before the spawn reply; Lampa must still get `exit`. (Task 4)
2. Cyrillic and spaces in player paths, arguments and the user folder must survive JSON, FFI and process launch. (Tasks 1, 5)
3. Port 8090 already answers with the user's own TorrServer: ours must not start, and exit must not kill theirs. (Task 2)
4. Port 38090 is taken on Linux: the user sees which port is busy, never a blank window or a silent new port. (Task 9)
5. Foreign files in the old install folder must survive the update. (Task 8)

## File Structure

| Path | Responsibility |
| --- | --- |
| `lampa-core/src/{player,torrserver,tray_settings,window_state,updater,commands,page,static_server}.rs` | Platform logic, no UI types |
| `page/lampa-shell.js` | NW.js emulation, TorrServer indicator, F11 (from `src-tauri/src/init.js`) |
| `windows-winui/` (+ `native/`, `scripts/bridge.js`, `installer/`) | Windows shell |
| `linux-gtk/` (+ `scripts/bridge.js`, `data/`, `arch/`) | Linux shell |
| `assets/icons/` | Icons, moved from `src-tauri/icons` in Task 12 |
| `binaries/` (git-ignored) | Downloaded TorrServer files |
| `tests/*.test.mjs` | Page script, manifest, version sync |

---

### Task 1: Core crate and external players

**Files:**
- Create: `lampa-core/Cargo.toml`, `lampa-core/src/lib.rs`, `lampa-core/src/player.rs`, `.cargo/config.toml`
- Modify: `.gitignore` (add `target/`, `bin/`, `obj/`, `binaries/`)

**Interfaces:**
- Produces: `pub type ExitSink = Arc<dyn Fn(u32, Option<i32>) + Send + Sync>`;
  `Players::new(on_exit: ExitSink) -> Players`; `Players::spawn(&self, path: &str, args: &[String]) -> Result<u32, String>`;
  `Players::kill(&self, id: u32)`;
  `player::local_get(port: u16, path: &str, headers: &HashMap<String, String>) -> Result<HttpResult, String>` with `HttpResult { status: u16, body: String }`;
  `player::ipc_exchange(path: &str, data: &str, timeout: Duration) -> Result<String, String>`.

- [ ] **Step 1: Write failing tests in `player.rs`**
  - `missing_player_is_an_error`: `spawn("C:/нет такого/плеер.exe", &[])` is `Err` containing `not found`.
  - `exit_code_and_unicode_argument_arrive`: spawn the test binary (`current_exe()`) copied to a temp dir named `Мой плеер`, with args that run an ignored helper test; the sink receives `(id, Some(0))` within 10 s.
  - `kill_ends_the_process`: a sleeping child is reported to the sink within 3 s of `kill(id)`.
  - `local_get_parses_chunked_and_plain`: a `TcpListener` thread answers `HTTP/1.1 200` chunked `5\r\nhello\r\n0\r\n\r\n`; result is `status == 200`, `body == "hello"`.
  - `local_get_rejects_header_injection`: path `"/a\r\nX: 1"` is `Err("bad path")`.
  - `ipc_exchange_times_out` (unix): a silent `UnixListener` gives `Err("mpv IPC timeout")` after the timeout.
- [ ] **Step 2:** `cargo test --manifest-path lampa-core/Cargo.toml` — fails to compile.
- [ ] **Step 3: Implement** by moving the bodies of `src-tauri/src/external.rs`, without Tauri types: the exit event becomes the `ExitSink`, `spawn_blocking` becomes the caller's thread. Remove finished children from the map (the current code leaks them).
- [ ] **Step 4:** Same command — PASS. Also `cargo fmt --manifest-path lampa-core/Cargo.toml -- --check`.
- [ ] **Step 5: Commit** `feat(core): внешние плееры без Tauri`

### Task 2: TorrServer in the core

**Files:** Create `lampa-core/src/torrserver.rs`

**Interfaces:**
- Produces: `TorrServer::new(exe: PathBuf, data_dir: PathBuf, port: u16) -> TorrServer`; `start(&self) -> Result<(), String>`; `restart(&self) -> Result<(), String>`; `stop(&self)`; `status(&self) -> Status`; `pub const PORT: u16 = 8090`; `Status { state: &'static str, version: Option<String>, port: u16, error: Option<String> }` with states `running | external | starting | stopped`.

- [ ] **Step 1: Write failing tests** (port from a bound-and-released listener, never 8090)
  - `missing_binary_reports_stopped`: `start()` is `Err` containing `не найден`; `status().state == "stopped"`.
  - `external_server_is_left_alone`: a listener answers `/echo` with `MatriX.152`; `start()` is `Ok`, state is `external`, version `MatriX.152`; after `stop()` the listener still answers.
  - `auth_protected_server_counts_as_alive`: a `401` answer gives `external` with `version == None`.
- [ ] **Step 2:** Run the core tests — fail.
- [ ] **Step 3: Implement** from `src-tauri/src/torrserver.rs`, keeping the arguments (`--port --ip 127.0.0.1 --path --logpath`) and the Windows Job Object. On Linux set `PR_SET_PDEATHSIG(SIGKILL)` in `pre_exec`. That signal fires when the *spawning thread* ends, so one dedicated thread that lives as long as the process must do every spawn (requests through a channel).
- [ ] **Step 4:** Core tests PASS on Windows, then in WSL: `wsl -d cachyos -- bash -lc 'CARGO_TARGET_DIR=~/.cache/lampa-target cargo test --manifest-path lampa-core/Cargo.toml'`
- [ ] **Step 5: Commit** `feat(core): TorrServer для Windows и Linux`

### Task 3: Settings, window state, updates

**Files:** Create `lampa-core/src/{tray_settings,window_state,updater}.rs`, `lampa-core/examples/verify_release.rs`

**Interfaces:**
- Produces: `tray_settings::{load(&Path) -> Result<bool, String>, save(&Path, bool) -> Result<(), String>}`;
  `WindowState { x, y, width, height: Option<i32>, maximized: bool }` (serde camelCase), `window_state::{load, save_atomic}`, `MIN_WIDTH = 800`, `MIN_HEIGHT = 500`;
  `updater::{check(current: &str) -> Result<Option<UpdateInfo>, String>, download_reviewed, Download, UpdateInfo, RELEASE_PAGE, clear_downloads}` with ANIVOX signatures (async, feature `net`).

- [ ] **Step 1: Port the modules with their tests** from `ANIVOX/src-tauri/anivox-core/src/{tray_settings,updater}.rs`, `ANIVOX/windows-winui/native/src/session.rs` (geometry only) and the example. Values: repository `AXELL2022/Lampa-Wraper`; `UPDATE_PUBKEY` is `plugins.updater.pubkey` from `src-tauri/tauri.conf.json`.
- [ ] **Step 2: Add tests**
  - `old_tray_file_is_read`: `{"minimize_to_tray": false}` written by 1.0.3 loads as `false`.
  - `too_small_window_is_dropped`: 100×800 loads with `width == None` and `height == None`.
  - `foreign_repository_is_rejected`: `is_allowed_download_url("https://github.com/AXELL2022/Anivox-Wraper/releases/download/v1/a.exe")` is `false`.
- [ ] **Step 3:** Core tests PASS with `--features net`.
- [ ] **Step 4: Commit** `feat(core): настройки, окно и проверка обновлений`

### Task 4: Page script and command dispatcher

**Files:** Create `page/lampa-shell.js`, `lampa-core/src/commands.rs`, `lampa-core/src/page.rs`, `tests/page_shell.test.mjs`; modify `package.json` (`"test": "node --test tests/*.test.mjs"`)

**Interfaces:**
- Consumes: Tasks 1–2.
- Produces: `Commands::new(players: Players, torr: Arc<TorrServer>) -> Commands`; `Commands::handle(&self, cmd: &str, args: Value) -> Result<Value, String>` (blocking);
  `page::script(bridge: &str, origin: &str) -> String`: bridge then page script, both guarded by `window.top === window && location.origin === <origin>`.
- Bridge contract for both shells: before the page script runs, `window.__lampaBridge = { invoke(cmd, args): Promise, on(event, fn) }`. The only event is `process-exit` with `{ id, code }`.
- Commands (argument names as in `init.js`): `lampa_spawn`, `lampa_kill`, `lampa_local_get`, `lampa_ipc_exchange`, `torrserver_status`, `torrserver_restart`, `open_url { url }`.

- [ ] **Step 1: Write failing JS tests** (`node:vm` with a fake `window` and bridge)
  - `exit before the spawn reply still reaches Lampa`: the bridge fires `process-exit {id: 7, code: 0}` and only then resolves `lampa_spawn` with `7`; the `exit` handler is called once with `0`.
  - `links go through open_url`: `nw.Shell.openExternal('https://x.y')` invokes `open_url` with that URL.
  - `existing TorrServer address is kept`: with `torrserver_url = 'http://nas:8090'` it stays; when empty it becomes `http://127.0.0.1:8090`.
  - `player status fetch is proxied`: `fetch('http://localhost:3999/requests/status.json')` invokes `lampa_local_get` with port `3999`; another URL uses the native fetch.
- [ ] **Step 2: Write failing Rust tests**: `unknown_command_is_an_error`; `open_url_accepts_only_http` (`file:///C:/Windows/notepad.exe` and `javascript:1` are `Err`); `script_is_guarded_by_origin`.
- [ ] **Step 3:** `npm test` and the core tests — fail.
- [ ] **Step 4: Implement.** Move `init.js`, replacing `__TAURI__` with the bridge. Keep exits of unknown ids in a map and deliver them when the spawn reply arrives. `open_url` uses `ShellExecuteW` on Windows and `xdg-open` on Linux.
- [ ] **Step 5:** Both test commands PASS. **Commit** `feat: скрипт страницы и команды оболочки`

### Task 5: C ABI

**Files:** Create `windows-winui/native/{Cargo.toml,src/lib.rs}`

**Interfaces:**
- Produces (same conventions as `ANIVOX/windows-winui/native/src/lib.rs`: UTF-8, 0/1 status, out string freed by `lampa_free`): `lampa_create(config_dir, web_bridge, torrserver_exe, callback, user)`, `lampa_start_torrserver`, `lampa_shutdown`, `lampa_invoke(handle, cmd, args_json, out)`, `lampa_page_script(handle, out)`, `lampa_window_load/save`, `lampa_tray_load/save`, `lampa_update_check/download/cancel`, `lampa_free`. Event JSON: `{"type":"process-exit","id":1,"code":0}`.

- [ ] **Step 1: Write failing tests**: `invoke_round_trip` (`torrserver_status` returns a `state`); `unicode_survives_the_abi` (`lampa_spawn` with path `C:/Мой плеер/а б.exe` returns an error containing that exact path); `null_handle_is_an_error`; `window_state_round_trip` in a folder named `Папка с пробелом`.
- [ ] **Step 2:** `cargo test --manifest-path windows-winui/native/Cargo.toml` — fail.
- [ ] **Step 3: Implement** by porting `finish`, `guarded`, `read_str`, `into_raw` and the create/free pattern.
- [ ] **Step 4:** PASS. **Commit** `feat(winui): C ABI над ядром`

### Task 6: WinUI window running Lampa

**Files:**
- Create: `windows-winui/{Lampa.WinUI.csproj,App.xaml,App.xaml.cs,Program.cs,LampaCore.cs,MainWindow.xaml,MainWindow.xaml.cs,TaskbarFullscreen.cs,WebViewHostFix.cs,app.manifest,nuget.config,scripts/bridge.js}`
- Modify: `scripts/fetch-torrserver.mjs`, `scripts/build-lampa.mjs`, `scripts/tauri-build.mjs`

**Interfaces:**
- Consumes: Task 5 exports.
- Produces: build output with `web\` (from `lampa-source/build/web`) and `TorrServer.exe` next to the exe; `MainWindow.ShowFromTray()`, `ExitApp()`, `SetTitleNote(string?)`.
- `fetch-torrserver.mjs --target windows|linux` writes `binaries/TorrServer-windows-amd64.exe` or `binaries/TorrServer-linux-amd64`; the linux check is the ELF magic `7f 45 4c 46`. `tauri-build.mjs` copies the Windows file to the old sidecar path, so Tauri still builds.

- [ ] **Step 1: Port the window** from ANIVOX without player, Shikimori, adblock, connection, recovery and settings parts. Keep `BrowserArgs`, windowed hosting, `WebViewHostFix`, the fullscreen code and geometry code unchanged.
- [ ] **Step 2: Set the Lampa specifics**
  - 48 px title bar with icon, «Lampa» and the note text; no buttons. Minimum size 800×500, default 1280×800.
  - `SetVirtualHostNameToFolderMapping("tauri.localhost", <exe>\web, DenyCors)`, then navigate to `http://tauri.localhost/`.
  - Accept web messages only when `e.Source` has origin `http://tauri.localhost`; post replies and events only to that origin.
  - Cancel top-level navigation to any other origin and open http(s) links in the browser; new windows likewise.
  - Instance key `com.lampa.desktop.winui`. Call `lampa_shutdown` on every exit path.
- [ ] **Step 3: Build:** `npm run build:lampa`, then `dotnet build windows-winui/Lampa.WinUI.csproj -c Release` — 0 errors.
- [ ] **Step 4: Verify with a copy of the real profile.** With the installed Lampa closed (ask the user to close it), copy `%LOCALAPPDATA%\com.lampa.desktop` to a temp folder and run with `LAMPA_PROFILE_DIR` and `LAMPA_CONFIG_DIR` set. Expected: the user's settings, history and plugins are there; `location.origin` is `http://tauri.localhost`; clicks, F11 in and out, resize and a second launch work; the TorrServer dot is green, or blue if one was already running; no `TorrServer.exe` started by this run remains after exit.
- [ ] **Step 5: Verify mpv:** start a video in external mpv, close it, and see the position saved in Lampa.
- [ ] **Step 6: Commit** `feat(winui): окно Lampa на WinUI 3`

### Task 7: Windows tray and update dialog

**Files:** Create `windows-winui/{TrayIcon.cs,MainWindow.Tray.cs,MainWindow.Updates.cs,UpdateDialog.cs}`

**Interfaces:** Consumes `lampa_tray_*`, `lampa_update_*`, `SetTitleNote`. Produces `CheckForUpdates(bool manual)`.

- [ ] **Step 1: Port `TrayIcon.cs`** with the menu «Открыть», «Сворачивать в трей», «Проверить обновления», separator, «Выход». Left click toggles the window; the close button hides it when the option is on (default on).
- [ ] **Step 2: Implement updates.** Check 3 s after start in Release builds only, silently. Use `TaskDialogIndirect` (add the comctl32 v6 dependency to `app.manifest`), because XAML dialogs draw under the WebView2 window. Copy text, buttons and messages from `src-tauri/src/updater.rs`; buttons «Обновить» / «Позже». Progress goes to `SetTitleNote("Загрузка обновления 40%")`. Run the verified installer with `/P /UPDATE`, then `ExitApp()`. If the release changed since review, show the dialog again.
- [ ] **Step 3: Verify:** tray actions, the saved option after a restart, and a manual check that reports the latest version or a readable error when offline.
- [ ] **Step 4: Commit** `feat(winui): трей и обновления`

### Task 8: Windows installer and migration from 1.0.3

**Files:** Create `windows-winui/installer/{lampa.nsi,build-installer.ps1,test-installer.ps1}`

**Interfaces:** Produces `windows-winui/installer/out/Lampa_<version>_x64-setup.exe`, flags `/P /S /UPDATE /R`.

- [ ] **Step 1: Port `test-installer.ps1` first** with key `LampaInstallerTest` and these added checks: the old folder holds `Update.exe` and `app-1.6.1\x.txt`, and both survive; the old `lampa.exe` and `TorrServer.exe` are gone; the new app is in `%LOCALAPPDATA%\Programs\LampaInstallerTest`; an unrelated product's key under the old name (no `MainBinaryName = lampa.exe`) is left alone; user data survives uninstall.
- [ ] **Step 2: Port `lampa.nsi` and `build-installer.ps1`.** Changes: new folder and key; `OLD_KEY` define (`Lampa`, overridden in tests); the Tauri install is recognised only by `MainBinaryName = lampa.exe`; the old folder is removed with plain `RMDir`; wait for `lampa.exe`, `lampa-winui.exe` and `TorrServer.exe` by full path, and end only processes running from our own folders.
- [ ] **Step 3: Add MSI removal:** find products with `MsiEnumRelatedProductsW` for `{9fed130b-07ce-5791-9ddf-aeb1eda5afd0}` through the NSIS System plugin, then `ExecWait 'msiexec /x <code> /passive /norestart'`. A non-zero code is logged and installation continues. Skip this block in builds with a test key.
- [ ] **Step 4:** `powershell -NoProfile -ExecutionPolicy Bypass -File windows-winui/installer/test-installer.ps1` — `failures: 0`.
- [ ] **Step 5: Commit** `feat(winui): установщик с переходом с Tauri`

### Task 9: GTK window running Lampa

**Files:** Create `lampa-core/src/static_server.rs`, `linux-gtk/{Cargo.toml,build.rs,src/main.rs,src/bridge.rs,src/vblank.rs,scripts/bridge.js}`

**Interfaces:**
- Produces: `static_server::start(root: PathBuf, port: u16) -> Result<StaticServer, String>`; `PORT = 38090`. Web root and TorrServer come from `/usr/lib/lampa-gtk/`, overridden by `LAMPA_WEB_DIR` and `LAMPA_TORRSERVER`.

- [ ] **Step 1: Write failing server tests**: `serves_index_with_mime`; `missing_file_is_404` (not `index.html`); `traversal_is_rejected` (`/../x`, `/%2e%2e/x`); `foreign_host_header_is_403` (protects from DNS rebinding); `wasm_js_css_svg_woff2_have_types`; `busy_port_names_the_port` (error contains the number).
- [ ] **Step 2: Implement** on `std::net::TcpListener`, bound to `127.0.0.1`, GET/HEAD only, one thread per connection. Tests PASS.
- [ ] **Step 3: Port the GTK shell** (`main.rs`, `vblank.rs`, `build.rs`, `persist_cookies`, size tracking) without excluded panels. Keep `GSK_RENDERER=gl`. Application id `com.lampa.desktop`. Plain header bar with the title and close buttons. Hide it on `enter-fullscreen` and show it on `leave-fullscreen`. The bridge accepts messages only while the page origin is `http://127.0.0.1:38090`. On a busy port show an `AlertDialog`: «Порт 38090 занят другой программой. Закройте её и запустите Lampa снова.»
- [ ] **Step 4: Verify in WSL** (WSLg): install missing packages only after asking the user; run `cargo test` and the app. Expected: Lampa opens, settings survive a restart, F11 works, the TorrServer dot is green, and `kill -9` of the app leaves no TorrServer process.
- [ ] **Step 5: Commit** `feat(gtk): окно Lampa на GTK4`

### Task 10: GTK tray and updates

**Files:** Create `linux-gtk/src/{tray.rs,updater.rs}`

**Interfaces:** Consumes `tray_settings`, `updater`. Produces `updater::check(window, manual: bool)`.

- [ ] **Step 1: Port `tray.rs` with its tests** and add the «Проверить обновления» item (`TrayEvent::CheckUpdates`); extend `menu_items_send_their_events` with it.
- [ ] **Step 2: Implement `updater.rs`** from ANIVOX's `install_command`, `install_error` and restart code, with a `gtk4::AlertDialog` («Обновить» / «Позже») and progress in the window title. Keep the tests for both functions; drop `--ask=4`, because there is no old Linux package to replace.
- [ ] **Step 3:** `cargo test --manifest-path linux-gtk/Cargo.toml` in WSL PASS. **Commit** `feat(gtk): трей и обновления`

### Task 11: Arch package

**Files:** Create `linux-gtk/arch/PKGBUILD`, `linux-gtk/data/com.lampa.desktop.desktop`, `.gitattributes`

- [ ] **Step 1: Port `PKGBUILD`**, keeping `_portable_flags` and `!lto`. Install the binary to `/usr/bin`, `web/` and `TorrServer` to `/usr/lib/lampa-gtk/`. `depends`: `gtk4 webkitgtk-6.0 gst-plugins-good gst-plugins-bad gst-libav`; `optdepends`: `mpv`, `polkit`. Add `!strip`, so the downloaded TorrServer stays untouched. `.gitattributes` forces LF for `PKGBUILD` and `data/*`.
- [ ] **Step 2:** Fetch the Linux TorrServer, run `makepkg -f` in WSL, then `pacman -Qlp` lists the binary, `web/index.html`, `TorrServer` (mode 755) and the desktop file.
- [ ] **Step 3: Commit** `feat(gtk): пакет для Arch`

### Task 12: Release pipeline, docs, Tauri removal

**Files:**
- Create: `scripts/generate-updater-manifest.mjs`, `tests/{updater_manifest,version_sync,updater_key}.test.mjs`, `CHANGELOG.md`
- Modify: `.github/workflows/release.yml`, `scripts/set-version.mjs`, `README.md`, `package.json`
- Delete: `src-tauri/`, `scripts/tauri-build.mjs` (icons move to `assets/icons/`)

- [ ] **Step 1: Ask the user to confirm the Tauri removal**, showing the results of Tasks 6–11. Without a yes, do the rest and keep `src-tauri/`.
- [ ] **Step 2: Write failing tests**: the manifest has exactly `windows-x86_64` (the NSIS file; old NSIS and MSI clients both fall back to this key) and `linux-x86_64`; all versions are equal; the key in the core equals the published key string.
- [ ] **Step 3: Implement.** Port the manifest script and `ANIVOX/.github/workflows/release.yml` (tests → Lampa web build → installer → makepkg in WSL → sign → manifest → `verify_release` → publish), keeping this repository's secret names. `set-version.mjs` updates every version file and lock file. Set 1.1.0.
- [ ] **Step 4:** `npm test`, the core, FFI and GTK tests, `cargo fmt --check` for each crate, the installer build and test all pass.
- [ ] **Step 5: Rewrite `README.md`** for the new structure and commands; add `## [1.1.0]` to `CHANGELOG.md`. **Commit** `feat!: переход с Tauri на WinUI 3 и GTK4`
- [ ] **Step 6: Real upgrade check, only with the user's yes.** Back up `%LOCALAPPDATA%\com.lampa.desktop` and `%APPDATA%\com.lampa.desktop`, then run the installer with `/P /UPDATE /R` over the installed 1.0.3. Expected: settings and history are kept, the old program is gone from «Приложения», and the foreign files in `%LOCALAPPDATA%\Lampa` are intact. The MSI path needs a clean machine or VM; report it as unverified if none is available.
