# Architecture

Neux is a Windows-only, pure native Rust desktop suite: a Dynamic Island overlay (notch) and a macOS-style Liquid Glass Dock. It targets Windows 10 (1903+) and Windows 11 x64 and renders directly on Win32, Direct3D 11, Direct2D 1, DirectWrite, WIC, DirectComposition, WinRT, and `wgpu` (DX12) — no Electron, WebView2, or Tauri.

## Workspace

The Cargo workspace (`Cargo.toml`, resolver 2) contains three crates:

| Crate | Path | Role |
| :--- | :--- | :--- |
| `neux` | root (`src/`) | Binary `neux.exe` (version 1.5.4): Dynamic Island overlay, native Settings window, update popup, platform services, local stores, updater, and CLI. Depends on `neux-dock`. |
| `neux-dock` | `crates/neux-dock` | Dock runtime, popups, widgets, system tray proxy, OS actions, layout, themes, text/icon rasterization. Depends on `neux-glass-wgpu`. |
| `neux-glass-wgpu` | `crates/neux-glass-wgpu` | Shared `wgpu` 31 + WGSL rendering engine: Liquid Glass blur/composite, UI quad pass, Genie warp, DXGI desktop capture, and offscreen PNG snapshots. |

Dependency direction: `neux` → `neux-dock` → `neux-glass-wgpu`.

Root dependencies include `windows = "0.58"`, `tokio` (multi-thread runtime capped at 2 worker threads named `neux-async`), `reqwest` 0.12 with `rustls-tls`, `serde`/`serde_json`, and `chrono`. The release profile uses `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, and `panic = "abort"`. On Windows, `build.rs` locates `rc.exe` and embeds `assets/branding/neux.ico` into the binary.

## Module Map

### `src/platform/` — Win32 / WinRT services

| Module | Responsibility |
| :--- | :--- |
| `events.rs` | `AppEvent` (including `from_command` for CLI commands), `EventBus`, `OverlayRuntimeState`, `TrayCommand`, `PreviewKind`, `WM_APP_WAKE` / `WM_APP_TRAY`. |
| `call.rs` | Discord Call Mode: detects a call, lowers media apps, presses Discord's mute shortcut, and holds notifications back. |
| `media.rs` | SMTC (`GlobalSystemMediaTransportControlsSessionManager`) watcher, transport controls, and album-art cache. |
| `audio_devices.rs` | WASAPI output device enumeration and default endpoint switching. |
| `audio_pulse.rs` | Output device peak meter envelope for Music Pulse. |
| `system_hud.rs` | Volume, brightness, Caps Lock, and input-language HUD watchers; battery, Wi-Fi, Bluetooth, and prayer card payloads. |
| `windows_osd.rs` | Windows native volume/brightness OSD suppression and direct WASAPI volume control. |
| `input_hook.rs` | Global hotkeys (`Ctrl+Alt+Space`, `Ctrl+Alt+T`, Spotlight) and `WH_KEYBOARD_LL` listener for volume keys and HUDs. |
| `tray.rs` | Win32 tray icon (`Shell_NotifyIconW`) and native popup menu (`TrackPopupMenuEx`). |
| `autostart.rs` | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Neux` autostart registry entry. |
| `fullscreen.rs` | 500 ms fullscreen detector using `SHQueryUserNotificationState` (`QUNS_RUNNING_D3D_FULL_SCREEN`) and foreground checks. |
| `monitors.rs` | Monitor enumeration, monitor selection (`primary` / `cursor` / `specific`), and overlay geometry. |
| `clipboard.rs` | Clipboard history watcher and persistence (`data/clipboard.json`). |
| `shelf.rs` | File Shelf store: files in `%LOCALAPPDATA%\Neux\Shelf`, metadata in `%APPDATA%\Neux\data\shelf.json`. |
| `notifications.rs` | WinRT `UserNotificationListener` watcher. |
| `ocr.rs` | WinRT offline OCR (`OcrEngine`, `SoftwareBitmap`). |
| `color_picker.rs` | Screen eyedropper using GDI `GetPixel`. |
| `webcam.rs` | Quick Mirror webcam preview via Media Foundation (`IMFSourceReader`). |
| `caffeine.rs` | Keep-awake via `SetThreadExecutionState`. |
| `privacy.rs` | Microphone/camera usage watcher from `CapabilityAccessManager\ConsentStore`. |
| `foreground.rs` | Foreground application category watcher. |
| `downloads.rs` | Downloads folder watcher for browser temp files (`.crdownload`, `.part`, `.partial`, `.download`) → Live Activities. |
| `local_api.rs` | Named pipe server `\\.\pipe\neux` (line-delimited JSON, default off). |

### `src/render/` — Direct2D / DirectWrite / pages / quick

| Module | Responsibility |
| :--- | :--- |
| `compositor.rs` | Win32 + D3D11 + Direct2D + DirectWrite + DirectComposition + WinRT `HostBackdropBrush` compositor with dynamic `SetWindowRgn` click-through. |
| `fonts.rs` | Font resolution: bundled Geist (default), bundled Plus Jakarta Sans, SF Pro (auto), Segoe UI; in-memory DirectWrite loading via `IDWriteFactory5`. |
| `icons.rs` | SF Symbols-style Direct2D vector icons and animated symbol rendering. |
| `icon_anim.rs` | Symbol animation math (`SymbolEffect`, `EffectFrame`). |
| `motion.rs` | Keyed animation store; lets the frame loop sleep when everything settles. |
| `spring.rs` | Damped harmonic oscillator spring physics with six presets (`Open`, `Close`, `PeekIn`, `PeekOut`, `IdleMini`, `HUD`). |
| `tokens.rs` | Centralized design tokens and geometry. |
| `gestures.rs` | Compact-island gesture classification and rubber-band nudge. |
| `text_input.rs` | Reusable single-line text buffer for input focus mode. |
| `branding.rs` | Embedded `neux.ico` and `neux-icon.png` loaders. |
| `ui_compact.rs` | Compact island rendering (HUD/popup variants, cross-dissolve). |
| `ui_expanded.rs` | Expanded notch shell and Media page renderer. |
| `pages/` | Expanded pages: `common.rs`, `shortcuts.rs`, `notes.rs`, `pomodoro.rs`, `todo.rs`, `water.rs`, `today.rs`, `widgets.rs`, `prayer.rs`, `peek.rs`, and Win32-free `runtime.rs`. |
| `quick/` | Quick Tools UI: `ask.rs` (Ask Neux panel), `clip_pill.rs` (smart clipboard pill), `ocr_toast.rs`, `shot_pill.rs` (screenshot pill). |

### `src/services/` — stores, updater, Ask, prayer, DLL-free helpers

| Module | Responsibility |
| :--- | :--- |
| `store.rs` | `SettingsState`, `SettingsStore`, schema v3 migration, atomic JSON writes, `app_data_dir()` / `local_data_dir()`, legacy XarrIsland migration. |
| `backup.rs` | Full backup/restore `.zip` (`manifest.json`, `settings.json`, `data/*`): format/version validation, zip-slip/symlink/entry/size limits, legacy settings migration, atomic data writes, `settings.json.bak`; excludes `ai.key.bin`, `ai.openai.key.bin`, and `logs/`. |
| `updater.rs` | GitHub Releases auto-updater (Stable/Beta channels, asset selection, PE validation, detached apply helper). |
| `activities.rs` | Live Activities state, `neux.exe` CLI command parsing (`activity`, `notify`, `timer`, `page`, `settings`), and `WM_COPYDATA` command payloads. |
| `ask.rs` | Ask Neux intent routing (math / currency / translate / chat) and background jobs. |
| `gemini.rs` | BYOK Gemini client (`generateContent`). |
| `dpapi.rs` | Windows DPAPI encryption/decryption for `ai.key.bin`. |
| `math.rs` | Safe recursive-descent arithmetic evaluator. |
| `currency.rs` | Frankfurter currency conversion with offline fallback and cache. |
| `translate.rs` | 25-language table and translation prompt builder. |
| `i18n.rs` | Typed English/Bahasa Indonesia string table (`Language`, `Strings`, `strings`, `text`), settings language helpers (`language_from_settings`, `language_from_json`, `active_language`), and English fallback for empty entries. |
| `lrclib.rs` | LRCLIB lyrics fetch and parsing. |
| `ical.rs` | RFC 5545 `.ics` fetch/parse with `RRULE` recurrence. |
| `agenda.rs` | Seven-day "This Week" agenda bucketing. |
| `weather.rs` | MET Norway weather fetch with 6-hour cache. |
| `prayer_calc.rs` | Astronomical prayer calculation with 15 calculation methods. |
| `prayer_runtime.rs` | Daily prayer schedule, next-prayer selection, and reminder detection. |
| `day_tint.rs` | Prayer-day colour wash. |
| `mood.rs` | Mascot mood selection and water-pace math. |
| `focus.rs` | Pomodoro state machine and daily stats (`data/focus.json`). |
| `todo.rs` | To-do tasks and reminders (`data/todo.json`). |
| `water.rs` | Hydration tracker (`data/water.json`). |
| `notes.rs` | Quick notes (`data/notes.json`, up to 12 notes). |
| `smart_clip.rs` | Smart clipboard text classification. |
| `qr_share.rs` | Pure-Rust QR encoder and ephemeral LAN HTTP file share server. |
| `sys_pulse.rs` | Win32 CPU / RAM / network telemetry sampler. |
| `widgets.rs` | Widgets Hub logic: slot cycling, moon phase, world clock, countdown, weather cache. |
| `mod.rs` | `WidgetService` trait and `ServiceRegistry` lifecycle manager. |

### `src/settings_window/`

- `mod.rs` — Native Settings window (`780x600` logical px, `WS_POPUP | WS_MINIMIZEBOX`, `WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW`). It owns its state in its own `thread_local` and communicates with the overlay only through `SettingsStore` and `AppEvent::SettingsChanged`.
- `sections.rs` — Declarative settings rows and layout. `Section` has 7 variants: `General`, `Dock`, `Notch`, `Media`, `Productivity`, `Widgets`, `About`. Controls address `SettingsState` fields by camelCase JSON-pointer paths; `build_patch` and `pages_patch` construct store patches. `PAGE_COUNT` is 10. The About section's `Show welcome tour` / `Tampilkan tur sambutan` button emits `Action::ShowOnboarding`.
- `controls.rs` — Reusable controls: pure geometry/editing logic plus Direct2D painters.
- `hero_preview.rs` — Sticky Live Hero Preview Cards for all 7 sections with per-section mode switchers.

### `src/update_popup.rs`

Native Liquid Glass "Update Available" popup (`440x316` logical px) rendered with Direct2D + DirectWrite + DirectComposition. Shows a hero header, version transition pill, release notes card, streaming download progress bar, and `Skip This Version` / `Later` / `Update Now` actions.

### `src/onboarding.rs`

Native first-run onboarding window (`560x440` logical px) rendered with Direct2D + DirectWrite + DirectComposition, following the `update_popup.rs` pattern. Three steps — **Welcome** (Dynamic Island + Dock overview), **Quick setup** (interactive checklist that immediately applies `general.launchAtStartup` plus registry autostart, `dock.enabled`, `general.language`, and `today.notifications` through `SettingsStore::update_patch` + `AppEvent::SettingsChanged`; the notifications row shows live `UserNotificationListener` access and either enables the existing service flow or opens Windows notification privacy settings), and **Done** (summary + **Open Settings** / **Finish**). `Back` / `Next` / `Skip` support is handled by pure navigation helpers (`Step`, `navigate`), and `hit_test` / layout rects are unit-tested. Finishing, skipping, closing, or pressing `Esc` persists `general.onboardingDone = true`. Opened automatically at startup when the flag is `false` (non-blocking) and reopened from **Settings → About → Show welcome tour** (`Action::ShowOnboarding`). All copy is localized in English and Bahasa Indonesia.

### `crates/neux-dock/src/`

| Module | Responsibility |
| :--- | :--- |
| `runtime/` | `DockRuntime`: dedicated thread, shared `GpuContext`, monitor dock windows, menu bar (`menu_bar.rs`), popups, hover previews, Alt+Tab switcher, and Genie overlays. |
| `popups/` | `mod.rs` (`PopupDrawList`, hit-testing), `launchpad.rs`, `spotlight.rs`, `control_center.rs`, `calendar.rs`, `notifications.rs`, `context_menu.rs`, `widget_bento.rs`. |
| `widgets/` | `mod.rs` (`DockWidget` trait, `WidgetRegistry`), `media.rs`, `shelf.rs`, `weather.rs`, `prayer.rs`, `sys_pulse.rs`, `tray_apps.rs`, `battery.rs`, `workspace.rs`, `clipboard.rs`, `games.rs`, `dev.rs`, `revenue.rs`, `social.rs`, `automations.rs`, `photo_gif.rs`, `ask_neux.rs`. |
| `tray_host.rs` | `Shell_TrayWnd` proxy: forwards `Shell_NotifyIcon` calls to Explorer and records live tray icons. |
| `tray_apps.rs` | Tray application scanner/activator (`NotifyIconSettings` registry + process snapshot). |
| `os_actions.rs` | Win32 OS action executors (media keys, clipboard, brightness, power, etc.) and local game library scanner. |
| `apps.rs` | Taskbar-eligible window tracking, `AppGroup` merging, focus/minimize/launch/close actions. |
| `audio.rs` | WASAPI master and per-PID volume control, mute, audio sessions, output devices. |
| `dnd.rs` | OLE `IDropTarget` for drag-to-pin, drag-to-reorder, and File Shelf drops. |
| `genie.rs` | Genie minimize/restore animation controller. |
| `icons.rs` | 64x64 icon extraction and WIC static/GIF decoding. |
| `ios_icons.rs` | 21 embedded iOS 26 / macOS Tahoe squircle icons. |
| `layout.rs` | Four-edge floating squircle tray layout with parabolic cosine hover magnification. |
| `preview.rs` | DWM live thumbnail hover flyout, and the screen copy behind frosted popups. |
| `memory.rs` | Gives memory back to Windows while Neux is idle and fetches it again when the pointer arrives. |
| `sf_icons.rs` | Direct2D vector icon rasterizer and cache. |
| `shell.rs` | Taskbar hiding/restoring, per-monitor work-area reservation, monitor enumeration, fullscreen detection, `shell_restore.json`. |
| `switcher.rs` | Alt+Tab window switcher. |
| `text.rs` | DirectWrite + Direct2D text rasterizer and LRU cache. |
| `themes.rs` | 13 built-in Dock themes (Glass, Stone, Solid). |
| `win32_window.rs` | Native Win32 layered window host. |

`lib.rs` defines `DockConfig`, `DockEdge`, `DockMonitorMode`, `DockThemePreset`, `DockGlassConfig`, `DockWidgetsConfig`, `DockLiveData`, `DockCallbacks`, and re-exports `DockRuntime` and the `neux-glass-wgpu` types used by the root crate.

### `crates/neux-glass-wgpu/src/`

| Module | Responsibility |
| :--- | :--- |
| `lib.rs` | `GpuContext` (DX12, `DxgiFromVisual`, Fxc shader compiler), `DCompSurfaceHost`, `GlassParams`, `GlassExtendedParams`, `UiQuad`, `GlassError`. |
| `glass_pass.rs` | Dual-Kawase + 12-tap Gaussian blur pyramid and Liquid Glass composite renderer (`shaders/liquid_glass.wgsl`). |
| `genie_pass.rs` | Genie Bezier mesh warp renderer (`shaders/genie_warp.wgsl`, 4608 vertices). |
| `ui_pass.rs` | Batched instanced UI quad renderer (`shaders/dock_ui.wgsl`) with a bounded texture cache (default 256 entries). |
| `capture.rs` | DXGI Desktop Duplication capture with `WDA_EXCLUDEFROMCAPTURE`, 50 ms first-frame timeout, change tracking, and `suspend()`. |
| `snapshot.rs` | Offscreen GPU frame readback and zero-dependency PNG encoder for visual QA. |

## Main Data Flows

### EventBus (`src/platform/events.rs`)

Background threads (media, HUD, clipboard, notifications, updater, local API, downloads, privacy, foreground, audio pulse) communicate with the Win32 UI thread through `EventBus`:

- `EventBus` is a cloneable handle around `Arc<EventBusInner>`: a `Mutex<VecDeque<AppEvent>>` queue (capacity 256; the oldest event is dropped when full) and an `AtomicIsize` HWND.
- `emit(event)` pushes the event and calls `PostMessageW(hwnd, WM_APP_WAKE, 0, 0)` (`WM_APP_WAKE = 0x8000 + 1`).
- The UI thread drains events with `drain()` in its message loop and updates `OverlayRuntimeState` (`hwnd`, `mode`, `fullscreen_hidden`, `expanded`, `input_focused`).
- `AppEvent` carries typed updates such as `MediaChanged`, `Hud`, `Popup`, `BatteryChanged`, `ClipboardUpdated`, `ShelfUpdated`, `NotificationsUpdated`, `OcrResult`, `SettingsChanged`, `TrayAction`, `LyricsUpdated`, `CalendarUpdated`, `AskReply`, `SysPulseUpdated`, `AudioLevel`, `PrivacyChanged`, `ForegroundChanged`, `Activity`, `PageNav`, `PageNavTo`, `StartTimer`, `OpenSettingsAtSection`, `Preview`, `UpdateAvailable`, and `RequestExit`.
- `TrayCommand` dispatches tray-menu actions; `PreviewKind` drives the 10 Settings preview triggers.

### SettingsStore (`src/services/store.rs`)

- Settings live in `%APPDATA%\Neux\settings.json` with `schemaVersion: 3` (`CURRENT_SCHEMA_VERSION = 3`).
- `SettingsState` is serialized in camelCase with serde defaults and contains `general`, `display`, `appearance`, `pages`, `shortcuts`, `hud`, `music`, `shelf`, `pomodoro`, `todo`, `water`, `today`, `widgets`, `prayer`, `askXarr`, `updates`, and `dock` (with a serde alias from legacy `taskbar`).
- `migrate_settings(raw)` merges the raw JSON over a default `SettingsState`, upgrades `schemaVersion` to 3, renames legacy `taskbar` to `dock`, applies the schema-v2 default hidden pages when migrating from schema < 2, moves the old default accents to `#0A84FF` when migrating from schema < 3, sanitizes values (clamps, enum validation, page order, shortcut tile padding), and auto-inserts the `shortcuts` page for older settings.
- `SettingsStore` wraps the state in an `RwLock`. `update_patch(patch)` deep-merges a JSON patch, deserializes, sanitizes, and persists with `write_json_atomic` (write to `*.json.tmp`, then rename with a Windows-safe fallback). `replace_state` applies an already-migrated `SettingsState` atomically (used by `services/backup.rs` full restore).
- `general.language` (`"en"` / `"id"`, default `"en"`) is normalized by `sanitize_settings`. UI surfaces read it at render time through `services/i18n.rs` (`strings(lang)`), so changing the language in Settings re-renders the window, tray menu, HUD/popup copy, and Update popup immediately via the existing `SettingsChanged`/`reload_json` path.
- `general.onboardingDone` (default `false`, serde default for legacy migration) tracks first-run onboarding completion; it is patched to `true` when the onboarding window is finished, skipped, or closed, and is not reset when the tour is reopened from Settings → About.
- `app_data_dir()` resolves `%APPDATA%\Neux` (falling back to `%USERPROFILE%\AppData\Roaming\Neux` or `.neux`) and runs a one-time zero-loss migration from `%APPDATA%\XarrIsland`: it copies `settings.json`, `ai.key.bin`, and `data/` without deleting the legacy directory.
- `local_data_dir()` resolves `%LOCALAPPDATA%\Neux` (falling back to `%USERPROFILE%\AppData\Local\Neux` or `%APPDATA%\Neux\local`).

### Updater (`src/services/updater.rs`)

- Checks GitHub Releases for `neuxora/neux`: `https://api.github.com/repos/neuxora/neux/releases/latest` for the Stable channel and `https://api.github.com/repos/neuxora/neux/releases?per_page=15` for the Beta channel.
- Parses SemVer tags, ignores drafts, skips pre-releases on Stable, and selects the best asset: the Inno Setup installer (`Neux-Setup-*.exe`) when running from an installed location, otherwise the portable `neux.exe` (with fallback to the other asset if only one exists).
- Downloads the asset to `%TEMP%\neux-update-<version>.exe`, validates HTTP status, minimum size (64 KiB), and PE `MZ` magic bytes, then writes `%TEMP%\neux-apply-update.ps1` and launches a hidden PowerShell helper with `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP` (never combining `DETACHED_PROCESS` with `CREATE_NO_WINDOW`).
- The helper waits for the old process to exit, then either runs the installer silently (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /DIR=<install dir>`) or replaces the portable executable and relaunches it. Logs go to `%TEMP%\neux-updater.log`.
- At startup, the update loop waits 4 seconds, checks when `updates.autoCheck` is enabled, and repeats every 4 hours. If `updates.autoInstall` is enabled and the executable is not a dev build path, it downloads and applies automatically; otherwise it emits `AppEvent::UpdateAvailable` and shows the update popup. `Settings → About` exposes `Check now`, `Install update`, and the Stable/Beta channel selector.

### Local API Named Pipe (`src/platform/local_api.rs`)

- Disabled by default (`general.localApi`); when enabled, `main.rs` spawns the pipe server on startup (restart required after toggling).
- Serves `\\.\pipe\neux` with an owner-only DACL (`D:P(A;;GA;;;OW)`) and `PIPE_REJECT_REMOTE_CLIENTS`, one client at a time.
- Protocol: newline-terminated JSON objects, max 4096 bytes per line (`MAX_LINE`). Replies are `ok`, `error: <reason>`, or `{"ok":true,"version":"<CARGO_PKG_VERSION>"}` for `ping`.
- Supported payloads:
  - `{"type":"activity", ...}` — same fields as the `activity` CLI.
  - `{"type":"notify","title":"...","body":"..."}` — notification popup.
  - `{"type":"timer","seconds":300,"label":"Tea"}` — countdown timer; `seconds` is `1..=86400`, `label` is optional (max 80 chars).
  - `{"type":"page","direction":"next"|"prev"}` or `{"type":"page","name":"music"}` — page navigation; names are validated against the 10-page list (`DEFAULT_PAGE_ORDER`).
  - `{"type":"settings","section":"notch"}` — open Settings at a section (`General`, `Dock`, `Notch`, `Media`, `Productivity`, `Widgets`, `About`, case-insensitive; defaults to `General`).
  - `{"type":"ping"}` — liveness/version check.
- Validation rejects unknown types, empty/oversized fields, out-of-range numbers, and unknown page/section names with `error: <reason>`. The API only triggers built-in app actions; it never executes arbitrary commands or accesses files.

### CLI `neux.exe` (`src/services/activities.rs`, `src/main.rs`)

- `main()` parses one-shot CLI commands before any GUI initialization and exits with code `0` on success or `1` on error (including when Neux is not running); errors are written to stderr and the Neux log. With no recognized command, `neux.exe` launches the GUI normally.
- Commands:
  - `activity --id <id> [--label <text>] [--value 0-100] [--done] [--fail] [--clear]`
  - `notify --title <text> [--body <text>]`
  - `timer <duration> [--label <text>]` — durations parsed with `ask::parse_timer` (`5m`, `90s`, `1h30m`; 1 s–24 h).
  - `page next|prev|<page-name>` — page names validated against `DEFAULT_PAGE_ORDER`.
  - `settings [section]` — opens Settings, optionally at a validated section (defaults to `General`).
- The CLI client finds the `NeuxOverlayWindow` window and sends payloads via `WM_COPYDATA`:
  - Legacy activity payload: serialized `ActivityMsg` with `COPYDATA_TAG = 0x5841_4354` ("XACT").
  - New commands: `CommandPayload` JSON (`{"cmd":"notify",...}`, `{"cmd":"timer",...}`, `{"cmd":"page",...}`, `{"cmd":"settings",...}`) with `COPYDATA_CMD_TAG = 0x5843_4D44` ("XCMD").
- The `WM_COPYDATA` handler applies activity payloads directly and maps command payloads to `AppEvent`s via `AppEvent::from_command`.
- `Activities` keeps running entries for 10 minutes without updates (`STALE_TTL = 600s`), removes Done/Failed entries after 4 seconds (`FINISHED_TTL = 4s`), and exempts countdown timers from the stale rule.
- The GUI process is single-instance via the `Local\Neux.SingleInstance` mutex; a second launch posts `WM_APP_OPEN_SETTINGS` to the existing overlay window and exits.

### Dock Data Bridge

`src/main.rs` owns the `DockRuntime` when the Dock is enabled and pushes live host data through `DockRuntime::update_live_data(DockLiveData { ... })` (media, weather, shelf paths, calendar events, audio devices, notifications, system stats, master volume/mute). `DockCallbacks` route Dock actions back to the overlay. The Dock runtime shares one `neux_glass_wgpu::GpuContext` across all monitor windows, popups, previews, the Alt+Tab switcher, and Genie overlays.

## Data Locations

| Path | Contents |
| :--- | :--- |
| `%APPDATA%\Neux\settings.json` | Atomic JSON configuration (`schemaVersion: 3`). |
| `%APPDATA%\Neux\ai.key.bin` | Windows DPAPI-encrypted Gemini API key (`CryptProtectData`, current-user scope). |
| `%APPDATA%\Neux\data\notes.json` | Quick Notes (up to 12). |
| `%APPDATA%\Neux\data\todo.json` | To-do tasks and reminders. |
| `%APPDATA%\Neux\data\focus.json` | Pomodoro daily stats. |
| `%APPDATA%\Neux\data\water.json` | Hydration intake and daily state. |
| `%APPDATA%\Neux\data\clipboard.json` | Clipboard history metadata. |
| `%APPDATA%\Neux\data\shelf.json` | File Shelf metadata. |
| `%APPDATA%\Neux\data\calendar-cache.json` | Cached iCal events. |
| `%APPDATA%\Neux\data\weather-cache.json` | Cached MET Norway weather (6-hour TTL). |
| `%APPDATA%\Neux\data\currency-cache.json` | Cached Frankfurter exchange rates. |
| `%APPDATA%\Neux\shell_restore.json` | Dock taskbar auto-hide restore backup. |
| `%LOCALAPPDATA%\Neux\Shelf\` | File Shelf copies and dropped files. |
| `%TEMP%\neux-update-<version>.exe` | Downloaded update asset. |
| `%TEMP%\neux-apply-update.ps1` | Generated updater helper script. |
| `%TEMP%\neux-updater.log` | Updater helper log. |
| `%LOCALAPPDATA%\Programs\Neux\neux.exe` | Default per-user installer location. |
| `%APPDATA%\XarrIsland\` | Legacy data source; copied once into `%APPDATA%\Neux` and left untouched. |

## Testing Strategy

- **Unit tests** live inline in `#[cfg(test)]` modules across the workspace. The suite contains 701 test functions: 489 in the root `src/`, 200 in `crates/neux-dock` (198 unit plus 2 integration tests in `tests/`), and 12 in `crates/neux-glass-wgpu`. Run them with `cargo test --workspace` (693 pass, 8 ignored by default).
- Pure logic is deliberately separated from Win32 so it can be tested without a live desktop: settings migration and sanitization, updater SemVer/JSON parsing and asset selection, activity/CLI command parsing and TTLs, `WM_COPYDATA` command payload parsing, local API line parsing, spring physics, font selection, Dock layout, popup draw lists and hit-testing, prayer calculations, and more.
- **Visual QA test**: `crates/neux-dock/tests/visual_qa_popups.rs` contains `render_all_9_popups_visual_qa`, marked `#[ignore]`. It renders nine Dock popups through the real `wgpu` DX12 `GlassRenderer` + `UiRenderer` + DirectWrite `TextRasterizer` + `SfIconRasterizer` + `IosIconCache` pipeline into PNGs over a dark desktop backdrop. Run it explicitly with:
  ```powershell
  cargo test -p neux-dock --test visual_qa_popups -- --ignored --nocapture
  ```
  Output PNGs are written to the `OUT_DIR` constant defined in that test file.
- **Windows-only**: non-Windows builds compile a stub `main` that prints a message; the real app, Win32 tests, and visual QA require Windows with a DX12-capable GPU.
- **Packaging check**: `scripts/build-installer.ps1` runs `cargo test` and `cargo build --release` (unless `-SkipBuild`), compiles `installer/neux.iss` with Inno Setup 6, copies the portable binary to `dist\`, and prints artifact sizes and SHA-256 hashes.
