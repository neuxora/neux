<div align="center">

<img src="assets/branding/neux-icon.png" alt="Neux Icon" width="96" />

# Neux

**Pure Native Rust Liquid Glass Dynamic Island & macOS-Style Dock Suite for Windows — by neuxie**

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D4?style=flat-square&logo=windows&logoColor=white)](https://github.com/neuxora/neux/releases)
[![Language](https://img.shields.io/badge/Language-Rust-DEA584?style=flat-square&logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![Stable Release](https://img.shields.io/badge/Release-v1.5.4-30D158?style=flat-square)](https://github.com/neuxora/neux/releases/latest)
[![Idle CPU](https://img.shields.io/badge/Idle%20CPU-0%25-30D158?style=flat-square)](#architecture-performance--security)
[![Tests](https://img.shields.io/badge/Tests-723%20passing-30D158?style=flat-square)](#building-from-source)

<br />

**[Download Windows Installer (v1.5.4 — Per-User, No Admin Required)](https://github.com/neuxora/neux/releases/latest/download/Neux-Setup-1.5.4.exe)**
&nbsp;&nbsp;•&nbsp;&nbsp;
**[Download Portable `neux.exe` (Single Executable)](https://github.com/neuxora/neux/releases/latest/download/neux.exe)**

**[Architecture](ARCHITECTURE.md)** &nbsp;•&nbsp; **[Contributing](CONTRIBUTING.md)** &nbsp;•&nbsp; **[Changelog](CHANGELOG.md)** &nbsp;•&nbsp; **[License](LICENSE)**

<br />

![Neux Hero Banner](docs/screenshots/hero-banner.png)

</div>

---

## What's New in v1.5

- **Discord Call Mode:** Music and videos get quieter while friends speak, notifications wait until the call ends, and the Notch shows the call time with a mute button that warns when you talk while muted. Turn it on in **Settings → Media → Discord Call**.
- **Much less memory while idle:** Neux hands memory back to Windows 20 seconds after you stop using it, and fetches it again as the pointer arrives.
- **Faster Launchpad and Spotlight:** Both start to appear in well under 0.1 s.
- **Spotlight learns what you use:** An empty search suggests the apps you open most, and results you often pick rank higher.
- **Quick commands in Spotlight:** Type `timer 10 min tea`, `note buy coffee`, `mute`, or `dark mode`. Search a site with `yt`, `gh`, or `maps`, and narrow files with words such as `pdf report`.
- **Store apps in Launchpad:** Microsoft Store apps are listed, and shortcuts to documents and web pages are left out.
- **A lighter Notch:** It uses less CPU by drawing fewer frames for lyrics and the idle mascot.
- **Menu bar along the top edge:** The active app with its icon and menus on the left; tray apps, battery, Wi-Fi, Spotlight, Control Center, and the clock on the right. Turn it on in **Settings → Menu Bar**, where it can have its own theme with a live preview.
- **Full-screen Launchpad:** Pages of app icons over a blurred desktop, with search on top and Liquid Glass folders.
- **Spotlight that starts small:** It opens as just the search bar, puts the Top Hit first, and completes the name while you type.
- **A Dock that moves with your music:** An equalizer on the media icon and a rim that glows in the color of the album.
- **Smoother Settings:** Scrolling and animations now follow the refresh rate of your display.
- **Alt+Tab without the Dock:** The window grid works with the Dock off, and an auto-hidden Dock stays hidden while you switch.
- **Liquid Glass in more places:** The Launchpad menu, tooltips, Notch cards, and the Settings, setup, and update windows share the look, with one default accent color.

See [CHANGELOG.md](CHANGELOG.md) for the full release history.

## Neux Liquid Glass Dock

Enable anytime in **Settings → Dock → Enable Neux Dock** (coexists seamlessly with the Dynamic Island, or run either standalone):

![Neux Dock Core Panels](docs/screenshots/dock-popups-1.png)

- **Divider-Free Unified Free Placement:** Drag any app, widget, Launchpad, Spotlight, Control Center, or Clock horizontally to place it anywhere on the Dock bar, with parabolic hover magnification and tactile hop/dip spring animations.
- **Native Windows 11/10 System Tray Proxy:** A lightweight background `Shell_TrayWnd` proxy forwards every `Shell_NotifyIcon` call to Explorer while rendering live tray apps in a grid in the **menu bar**, also with the Dock off — left-click and right-click deliver authentic native Windows tray windows and context menus, plus a one-click **Windows** overflow button.
- **Top-Center Spotlight & macOS Launchpad:** 620 px Spotlight Search anchored below the Dynamic Island (apps, files, math, URLs, commands), full-screen paged Launchpad with custom profile avatar/name & power controls, and 2-way WASAPI Control Center audio sync with per-app volume mixer and detailed output devices.

![Neux Dock Modular Widgets](docs/screenshots/dock-popups-2.png)

- **Modular Widgets & Expanded Context Menu:** Uncapped smooth-scrolling **Gaming Hub** with real Steam/Epic game icons, Dock-resizable **Photo & Animated GIF** widget (`Auto / 1:1 / 4:3 / 16:9` with single-slot GPU texture reuse), **Weather**, **Prayer Times**, **Virtual Desktops (Spaces)**, **Calendar**, **Notifications**, and right-click app menus with **New Window**, **Run as Administrator**, **Open File Location**, **Pin/Unpin**, **Minimize/Restore**, **Close Window**, and **End Task**.
- **Menu Bar:** The active app and its menus, status icons, and the clock along the top edge. It works with the Dock on or off and leaves room for the Notch.
- **Alt+Tab Window Grid:** One live thumbnail per window in most-recently-used order, on the monitor under the cursor.
- **Music Player with Synced Lyrics:** Transport controls, seek bar, and wrapped lyrics in the Dock, or popped out as a floating glass window you can drag anywhere.
- **Invisible-Scrollbar Smooth Scrolling:** Exponential inertia wheel scrolling everywhere with zero cluttered scrollbar bars.

---

## Why Neux?

Most desktop overlay utilities ship an embedded Chromium browser, consuming hundreds of megabytes of RAM before you even click them. **Neux** is built from the ground up in **pure native Rust** directly on top of Windows graphics and compositor APIs — **zero Electron, zero WebView2, zero Tauri**.

- **Direct GPU Rendering Pipeline:** Built on Win32, Direct3D 11, DXGI premultiplied composition swapchains, Direct2D 1, DirectWrite, WIC, DirectComposition, and WinRT `HostBackdropBrush`. Dynamic `SetWindowRgn` hardware click-through keeps every pixel outside the island transparent to mouse input.
- **Six-Preset Spring Physics with 0% Idle CPU:** Every expansion, collapse, peek, and HUD bounce runs on a sub-stepped damped harmonic oscillator (`mass = 1.0`) with six tuned presets (`Open`, `Close`, `PeekIn`, `PeekOut`, `IdleMini`, `HUD`). Once springs settle (`|v| < 0.05` and `|Δ| < 0.1`), the render timer stops completely, background threads park on `Condvar`s, the Tokio runtime stays capped at 2 workers, and `IDXGIDevice3::Trim()` releases transient GPU buffers.
- **iOS 26 Liquid Glass Material Engine:** Real GPU `CompositionEffectBrush` (`CLSID_D2D1GaussianBlur` + `CLSID_D2D1Saturation`) in **Regular** (22 px blur, 1.45× saturation) and **Clear** (11 px blur, 1.65× saturation) styles over `HostBackdropBrush`, layered with a 3.5 px inner curved lens bevel, a diagonal 135° outer specular rim, and a cursor-reactive radial sheen. Switch freely between **Classic Top-Edge Notch** and **Floating Pill** shapes, with automatic fallback when Windows Transparency is off or Battery Saver is active.
- **Crisp Native Typography & Vector Iconography:** Ships bundled Geist (default) and Plus Jakarta Sans static fonts loaded in-memory via `IDWriteFactory5` (zero disk writes), with an App Font switcher for locally installed SF Pro or Segoe UI, and renders 59 custom SF Symbols-style Direct2D vector paths with live symbol animations (`Bounce`, `Rotate`, `Wiggle`, `VariableWave`) that respect Windows Reduced Motion.

---

## Complete Feature Guide

### Compact Island & Smart Modes

![Compact Modes](docs/screenshots/compact-modes.png)

The compact island sits cleanly at the top center of your display and adapts automatically to what you are doing:

- **Classic Notch & Floating Pill:** Choose between a top-edge notch with concave ears (`classic`) or a detached floating pill (`floating`), with four themes (`Obsidian`, `Frost`, `Midnight`, `Custom`), custom `#RRGGBB` accent color, adjustable glass tint (`0–100%`), and corner radius scaling (`0.5×–2.0×`).
- **Minimal Idle Strip & Adaptive 2 px Micro-Progress Strip:** Shrinks down to a sleek minimal bar when idle, with an optional 2 px bottom micro-progress strip that surfaces live progress from Pomodoro, Music playback, or daily Water intake.
- **Context Rim Glow & Day Tint:** Subtle 1 px context-colored rim stroke around the island squircle, plus optional Day Tint that gently washes the rim and glass tint across the day (synced to prayer anchors when enabled, or fixed daylight phases).
- **Music Pulse:** Output peak meter thread (active only while compact, playing, and not in reduced motion) drives a subtle shell breathe, rim glow modulation, and real-time equalizer amplitude.
- **Full Mascot Idle & Moods:** Original vector Neux mascot with a dedicated **Full Mascot Idle** glowing-eyes Dynamic Island mode (cursor tracking, hover joy, Sparkle & Surprised reactions) and 6 reactive moods prioritized as **Happy → Sleepy → Focus → Thirsty → Music → Idle**.
- **Compact Synced Lyrics:** Displays live time-synced lyrics right inside the compact pill with smooth slide-up crossfades and instrumental `♪` gaps, synchronized with the expanded Music page toggle.
- **Live Activities Pill:** Shows deterministic progress rings (`0–100%`), indeterminate spinners, countdown timers (`m:ss`), `+N` overflow counts, and 4-second Done/Failed states from scripts, downloads, or quick timers.
- **Downloads Activity:** Watches your Downloads folder via `ReadDirectoryChangesW` and turns active downloads into clickable Live Activities that open the file on click.
- **Mic & Camera Privacy Dots:** Monitors Windows ConsentStore for active microphone (orange dot) and webcam (green dot) usage with a brief 2.5 s popup alert.
- **Screenshot Pill:** Detects copied screenshots (`ClipboardImage`) and offers instant **Shelf** (save PNG directly to File Shelf) and **Text** (run WinRT offline OCR) chips.
- **Smart Clipboard Pill:** Automatically classifies copied text — math expressions, currency amounts (with live conversion), URLs, and `@HH:MM` timed to-dos — and surfaces one-click action chips.
- **System HUDs, Windows OSD Replacement & Status Cards:** Volume (with zero-flicker WASAPI interception, `2% / 4% / 5%` steps, and headset/wheel callback detection), Brightness (with native Windows 10/11 OSD suppression and fullscreen HUD peek), Caps Lock, and Input Language HUDs with rubber-band bounce at 0% / 100%, plus an **iOS MagSafe Charging Card**, **Bluetooth Device Battery Card** (friendly name + battery via `CM_Get_DevNode_PropertyW`), and **Wi-Fi Status Popup**.
- **Celestial Liquid Glass Prayer Time Card:** A 6-second prayer alert card featuring 5 time-of-day sky themes (Subuh dawn, Dzuhur sky, Ashar amber, Maghrib sunset, Isya starry indigo), a sun or moon that rises into the card, chime sound, and optional SMTC media auto-pause.

---

### All 10 Expanded Island Pages

Hover (or click, if configured) the compact island to expand into your workspace. Four core slides — **Music**, **Shortcuts**, **File Shelf & Clipboard**, and **Widgets Hub** — are enabled by default for a clean, focused dock, and all 10 pages can be toggled or reordered anytime in **Settings → Notch → Pages**.

![Expanded Pages 1](docs/screenshots/expanded-pages-1.png)

1. **Music & LRCLIB Synced Lyrics + Audio Output Switcher**
   - Full Windows SMTC integration with WIC-decoded album art, adaptive ambient glow, interactive seek bar (`elapsed / -remaining`), and borderless transport controls.
   - Multi-stage **LRCLIB** lyrics engine with YouTube Music metadata normalization, duration-aware strict matching, offline Japanese Kanji and kana → Hepburn romaji and Korean Hangul → Revised Romanization, a **Settings → Media → Lyrics** group (display mode, line order, sync offset, tolerance, opacity), and a 2-column split lyrics view.
   - Inline **WASAPI Audio Output Switcher** to switch default Windows playback devices directly from the island without opening Windows Sound settings.
2. **Shortcuts Control Center**
   - A 2×4 Liquid Glass tile grid with stateful active glows (Caffeine, Mute, Focus, Mirror).
   - Pick any 8 slots from **12 built-in actions**: *Ask Neux*, *Smart OCR*, *Color Picker*, *Quick Mirror*, *Caffeine*, *5m Timer*, *Mute Audio*, *Settings*, *Focus*, *+Water*, *Quick Note*, and *QR Share*.
3. **File Shelf & Clipboard History**
   - **File Shelf:** Native OLE `IDropTarget` and outbound `DoDragDrop` (`CF_HDROP` / `CF_UNICODETEXT`) — drag files onto the island to auto-expand the shelf, and drag them back out into any app.
   - **Local QR AirDrop File Share:** Pure-Rust ISO/IEC 18004 QR encoder + ephemeral LAN HTTP server (`GET /<token>/<filename>`) with automatic 5-minute expiration — scan from your phone on the same Wi-Fi to download any shelf file instantly.
   - **Clipboard History:** Tracks copied text (`5–50` items, optional persistence across restarts), supports pin/copy, and automatically excludes password managers.
4. **Pomodoro Focus Timer**
   - Configurable Focus (`5–90 min`), Short Break (`1–30 min`), and Long Break (`5–60 min`) durations with a 4-round tracker.
   - **Smart Flow Mode** mutes non-critical HUD popups while focusing, **Context Awareness** gently nudges you to start a session after coding continuously, and **Focus Summary** delivers a recap peek when a session wraps up.
5. **To-do & iCal Calendar**
   - Persistent task list with ordered-task mode and inline `@HH:MM` or `@HH:MM-HH:MM` timed reminders featuring a compact **5 / 10 / 15 min snooze peek**.
   - Month and Week calendar views with **RFC 5545 `.ics` subscription + `RRULE` recurrence** support and **Meeting Countdown** peeks with one-click **Join** links.

![Expanded Pages 2](docs/screenshots/expanded-pages-2.png)

6. **Water Reminder**
   - Track daily hydration with customizable daily goals (`1000–4000 ml`), bottle sizes (`100–1000 ml`), active hours schedule, and optional Status Ring integration next to the compact clock.
7. **Today Hub**
   - Unified view of Windows notifications (via `UserNotificationListener`) rendered with **real Windows app logos** (`AppInfo.DisplayInfo.GetLogo` decoded into rounded GPU squircles), alongside a 7-day **This Week** agenda strip.
8. **Widgets Hub**
   - Two customizable side-by-side widget slots selectable from 10 live cards: **Live System Pulse** (native Win32 CPU%, RAM%, and Network ↓/↑), **Weather** (MET Norway with 6 h cache), **World Clock** (dual configurable cities), **Next Prayer**, **This Week**, **Water**, **Focus Today**, **Battery**, **Moon Phase**, and **Countdown** (New Year, Ramadan, Eid al-Fitr, Eid al-Adha, Independence Day, Christmas).
9. **Prayer Times**
   - Astronomical prayer calculation supporting **15 calculation methods** (Kemenag Indonesia, JAKIM Malaysia, MUIS Singapore, Umm al-Qura, Gulf, Dubai, Egyptian, Diyanet Turkey, Karachi Hanafi/Shafi'i, ISNA, MWL, UOIF, Russia, Tehran) with a glowing cyan-purple sky-arc visualization, per-prayer minute adjustments (`-30` to `+30 min`), 10-minute early reminders, sound chime, and SMTC auto-pause.
10. **Quick Notes / Scratchpad**
    - Persistent scratchpad (up to 12 notes stored locally) with one-click **Copy** and **Ask Neux** handoff.

---

### iOS 26 Liquid Glass Floating Dock

At rest, the bottom page indicator stays completely unobtrusive as pure minimalist dots. Hovering over the dots smoothly morphs them into a **floating Liquid Glass icon dock** featuring a spring-sliding accent-tinted active lens, macOS Dock-style hover magnification, and unclipped tooltip pills for instant page jumping.

---

### Quick Tools & AI

![Quick Tools](docs/screenshots/quick-tools.png)

- **Ask Neux (`Ctrl + Alt + Space`):**
  - **Offline Math:** Instant expression evaluation (`+ - * / % ^ × ÷ ()`).
  - **Live Currency Converter:** Type queries like `100 usd to idr =` (auto-sends on `=`) or `$49 to eur` via Frankfurter with offline fallback.
  - **Quick Countdown Timers:** Start or stop named countdown timers directly from the prompt; they appear in the compact island (`m:ss`) even if external Live Activities are turned off.
  - **25-Language Translate (`Tab`):** Side-by-side translation across 25 languages with auto-detect and persisted source/target pair.
  - **BYOK Gemini Chat:** Supports `Gemini 2.5 Flash`, `Gemini 2.5 Pro`, and `Gemini 2.0 Flash`. Your API key is encrypted with Windows DPAPI (`CryptProtectData`) into `ai.key.bin` and is never written to `settings.json`.
- **Smart OCR (`Ctrl + Alt + T`):** Launches Windows screen snipping (`ms-screenclip:`), runs **WinRT offline OCR** locally, copies the extracted text, and presents an OCR toast with a one-click **"Ask about this text"** handoff into Ask Neux.
- **Live Interactive Eyedropper:** Enters live cursor-tracking color pick mode — **Left-Click** locks and copies `#RRGGBB` to the clipboard with a chime; **Right-Click** or **Esc** cancels.
- **Media Foundation Quick Mirror:** Native Windows 11 webcam preview powered by Windows Media Foundation (`MFEnumDeviceSources` + `IMFSourceReader` RGB32) right inside the island.
- **Caffeine Keep-Awake:** Prevents display sleep via `SetThreadExecutionState` with a subtle compact amber indicator dot and guaranteed RAII `Drop` state restore on toggle-off or exit.

---

### Native Settings Window & Live Preview Studio

![Settings & Preview Studio](docs/screenshots/settings-studio.png)

Open Settings from the system tray or the Shortcuts page to access a native Direct2D iPadOS 26 / macOS Tahoe-inspired interface across **8 organized sections** (General, Dock, Menu Bar, Notch, Media, Productivity, Widgets, About):

- **Dedicated Live Hero Preview & Studio:** Includes a 6-mode **Live Notch Hero Card** (`Idle`, `Mascot`, `Music`, `HUD`, `Popup`, `Activity`) with animated mascot expressions plus **10 live feature preview triggers** grouped into *HUD & System* (Volume HUD, Bluetooth Card, MagSafe Charging Card, Download Activity), *Alerts & Prayer* (Prayer Time Card, Notification Banner, Focus Summary Peek), and *Quick Tools* (Color Picker, Quick Mirror, Caffeine).
- **Multi-Monitor & Auto-Scale:** Pin the island to your **Main display**, **Follow cursor** (250 ms hysteresis), or a **Specific monitor**, with automatic scale adaptation (`Auto`, `100%`, `115%`, `130%`, `150%`) and automatic hide in fullscreen apps/games (`QUNS_RUNNING_D3D_FULL_SCREEN` + foreground occlusion check).
- **GitHub Releases Auto-Updater:** Checks GitHub Releases (`neuxora/neux`) automatically on startup (4-second non-blocking delay, then every 4 hours; toggleable in *Settings → About*) or on demand via **Check now**, validates downloaded PE headers before applying, and supports silent upgrades for both Inno Setup installations and portable `neux.exe` builds.
- **English & Bahasa Indonesia:** Switch the interface language anytime in *Settings → General → Language* (`English` / `Bahasa Indonesia`). The Settings window, tray menu, system HUD/popup copy, and Update popup re-render immediately without restarting Neux; the choice is persisted as `general.language` (`"en"` / `"id"`).
- **First-Run Onboarding:** On first launch (until `general.onboardingDone` is `true`), Neux opens a native 3-step welcome window: *Welcome* (a quick tour of the Dynamic Island and Neux Dock), *Quick setup* (launch at startup, Neux Dock, language, and Windows notifications, applied immediately as you toggle them), and *Done* (a summary with **Open Settings** and **Finish**). **Skip** is available on every step, and closing the window marks onboarding complete. Reopen it anytime from *Settings → About → Show welcome tour* without resetting your settings.

---

## Keyboard Shortcuts & Gestures

| Shortcut / Gesture | Context | Action |
| :--- | :--- | :--- |
| `Ctrl + Alt + Space` | Global | Open **Ask Neux** (Math, Currency, Timers, Translate, Gemini) |
| `Ctrl + Alt + T` | Global | Launch **Smart OCR** screen snip |
| `Tab` | Inside Ask Neux | Toggle between **Ask** and **Translate** tabs |
| `Esc` | Quick Tools / Eyedropper | Close Ask Neux or cancel Live Eyedropper |
| `Left` / `Right` Arrow | Expanded Island (not typing) | Switch to previous / next page |
| **Hover** (or **Click**) | Compact Island | Expand the island (configurable in *Settings → Notch → Open the notch*) |
| **Middle Click** | Compact or Expanded | Play / Pause current media |
| **Swipe Left / Right** (`≥ 28 px`) | Compact Island | Next / Previous media track |
| **Press & Hold** (`550 ms`) | Compact Island | Open **Ask Neux** |
| **Scroll Wheel** | Expanded Island | Scroll overflowing lists, or switch pages outside lists |
| **Horizontal Wheel (`WM_MOUSEHWHEEL`)** | Compact / Expanded | Seek media `±5 s` (compact) or switch pages (expanded) |
| **Drag & Drop Files** | Compact or Expanded | Auto-expands to **File Shelf** and stages dropped files/text |

---

## Developer Integrations

### CLI Commands

`neux.exe` doubles as a one-shot CLI client for the running island. Commands are delivered over `WM_COPYDATA` to the running Neux window, so they work even when the Local API is disabled. With no arguments, `neux.exe` launches the app normally.

```text
neux.exe activity --id <id> --label <text> [--value 0-100] [--done] [--fail] [--clear]
neux.exe notify --title <text> [--body <text>]
neux.exe timer <duration> [--label <text>]
neux.exe page next|prev|<page-name>
neux.exe settings [section]
```

- `activity` pushes live progress into the island (*Settings → General → Live Activities*, enabled by default). Omit `--value` to show an indeterminate spinner; pass `0–100` for a deterministic progress ring. `--done` shows a green checkmark and `--fail` shows a red cross; both auto-dismiss after **4 seconds**. `--clear` removes the activity immediately. Stale running entries with no update for **10 minutes** are pruned automatically.
- `notify` shows a notification popup in the island. `--title` is required; `--body` is optional.
- `timer` starts a countdown timer in the island. Durations accept `s`, `m`, and `h` units (`5m`, `90s`, `1h30m`), from **1 second to 24 hours**. `--label` is optional (up to 80 characters).
- `page` navigates the expanded island: `next`, `prev`, or a page name (`music`, `shortcuts`, `shelf`, `notes`, `pomodoro`, `todo`, `water`, `today`, `widgets`, `prayer`). Navigating to a page hidden in Settings is a no-op.
- `settings` opens the Settings window; pass a section (`General`, `Dock`, `Menu Bar`, `Notch`, `Media`, `Productivity`, `Widgets`, `About`) to jump straight to it. Defaults to `General`.
- All commands exit with code `0` on success, or `1` if Neux is not running or the arguments are invalid (the error is written to stderr and the Neux log).

**PowerShell Examples:**

```powershell
$neux = "$env:LOCALAPPDATA\Programs\Neux\neux.exe"

# Live activity
& $neux activity --id build --label "cargo build"
cargo build --release
if ($LASTEXITCODE -eq 0) {
    & $neux activity --id build --label "Build done" --done
} else {
    & $neux activity --id build --label "Build failed" --fail
}

# Notification, timer, page navigation, and Settings
& $neux notify --title "Deploy Complete" --body "Production deploy is live"
& $neux timer 5m --label "Tea"
& $neux page music
& $neux settings notch
```

---

### Local Named Pipe API

Disabled by default for security. Enable **Settings → General → Local API** and restart Neux to serve the local named pipe `\\.\pipe\neux`.

- **Security:** Enforces an owner-only Windows DACL (`D:P(A;;GA;;;OW)`) and `PIPE_REJECT_REMOTE_CLIENTS` — only processes running under your Windows user account on the local machine can connect.
- **Protocol:** Send one newline-terminated JSON object per line (max **4 KiB**). Neux responds with `ok`, `error: <reason>`, or a JSON line for `ping`.
- **Scope:** The API only triggers built-in Neux actions (activities, notifications, timers, page navigation, Settings). It cannot execute commands or access files.

**Supported Payloads:**

```json
{"type":"activity","id":"build","label":"cargo build","value":40,"done":false,"fail":false,"clear":false}
{"type":"notify","title":"Deploy Complete","body":"Production deploy is live"}
{"type":"timer","seconds":300,"label":"Tea"}
{"type":"page","direction":"next"}
{"type":"page","direction":"prev"}
{"type":"page","name":"music"}
{"type":"settings","section":"notch"}
{"type":"ping"}
```

- `timer`: `seconds` is an integer from `1` to `86400`; `label` is optional (up to 80 characters).
- `page`: use either `direction` (`next` or `prev`) or `name` (one of `music`, `shortcuts`, `shelf`, `notes`, `pomodoro`, `todo`, `water`, `today`, `widgets`, `prayer`). Unknown names are rejected.
- `settings`: `section` is optional and defaults to `General`; valid sections are `General`, `Dock`, `Menu Bar`, `Notch`, `Media`, `Productivity`, `Widgets`, `About` (case-insensitive).
- `ping`: replies with `{"ok":true,"version":"1.5.4"}` (the running Neux version) and does not change any state.

**PowerShell Client:**

```powershell
$pipe = New-Object System.IO.Pipes.NamedPipeClientStream('.', 'neux', 'InOut')
$pipe.Connect(2000)
$writer = New-Object System.IO.StreamWriter($pipe); $writer.AutoFlush = $true
$reader = New-Object System.IO.StreamReader($pipe)

$writer.WriteLine('{"type":"ping"}')
$reader.ReadLine()  # {"ok":true,"version":"1.5.4"}

$writer.WriteLine('{"type":"timer","seconds":300,"label":"Tea"}')
$reader.ReadLine()  # ok

$writer.WriteLine('{"type":"notify","title":"Hello","body":"From PowerShell"}')
$reader.ReadLine()  # ok

$pipe.Dispose()
```

**Python Client:**

```python
import json

with open(r"\\.\pipe\neux", "r+b", buffering=0) as pipe:
    for payload in [
        {"type": "ping"},
        {"type": "timer", "seconds": 300, "label": "Tea"},
        {"type": "notify", "title": "Hello", "body": "From Python"},
    ]:
        pipe.write((json.dumps(payload) + "\n").encode("utf-8"))
        print(pipe.readline().decode("utf-8").strip())  # JSON for ping, ok for others
```

---

## Installation & Building from Source

### Option 1 — Windows Installer (Recommended)

Download and run **[Neux-Setup-1.5.4.exe](https://github.com/neuxora/neux/releases/latest/download/Neux-Setup-1.5.4.exe)**.

- Installs per-user into `%LOCALAPPDATA%\Programs\Neux` — **no administrator privileges required**.
- Includes optional Start Menu shortcut, Desktop icon, and Windows startup toggle (`HKCU\...\Run\Neux`), plus a clean uninstaller.
- Supports one-click silent in-place upgrades from **Settings → About → Install update** (choose **Stable** or **Beta** channel anytime).

### Option 2 — Portable Executable

Download **[neux.exe](https://github.com/neuxora/neux/releases/latest/download/neux.exe)** and run it from any folder. No installation required. Built-in auto-updates swap the executable cleanly on relaunch.

> **Automatic Migration from Legacy XarrIsland:** On first launch, if `%APPDATA%\Neux\settings.json` does not exist yet and a legacy `%APPDATA%\XarrIsland` directory is found, Neux automatically copies `settings.json`, `ai.key.bin`, and `data/` into `%APPDATA%\Neux` without deleting your legacy backup.

### Building from Source

See [CONTRIBUTING.md](CONTRIBUTING.md) for commit conventions, PR guidelines, and bug reporting.

**Prerequisites:**
- Windows 10 (1903+) or Windows 11 (x64)
- [Rust toolchain](https://rustup.rs/) (`stable-x86_64-pc-windows-msvc`) with Visual Studio Build Tools
- *(Optional, for packaging the installer)* [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install -e --id JRSoftware.InnoSetup`)

```powershell
git clone https://github.com/neuxora/neux.git
cd neux

# Run the full unit test suite (696 tests across workspace)
cargo test --workspace

# Build the optimized release binary (target\release\neux.exe)
cargo build --release

# (Optional) Build both dist\Neux-Setup-1.5.4.exe and dist\neux.exe with SHA-256 hashes
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

---

## Architecture, Performance & Security

See [ARCHITECTURE.md](ARCHITECTURE.md) for the workspace crate map, module layout, data flows, and testing strategy.

### Tech Stack

| Layer | Technology |
| :--- | :--- |
| **Language & Runtime** | Rust 2021 (`windows = "0.58"`, `opt-level = "z"`, fat LTO, stripped symbols) |
| **Graphics & Glass** | Direct3D 11, DXGI Premultiplied Swapchain, Direct2D 1, DirectWrite (`IDWriteFactory5`), WIC, DirectComposition, WinRT `HostBackdropBrush` + `CompositionEffectBrush` |
| **Windowing & Input** | Win32 (`WS_EX_TOPMOST \| WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE \| WS_EX_NOREDIRECTIONBITMAP`), dynamic `SetWindowRgn`, `RegisterHotKey`, `WH_KEYBOARD_LL`, OLE `IDropTarget` / `DoDragDrop` |
| **Platform Services** | WinRT SMTC, WASAPI Audio & Loopback, Windows Media Foundation, WinRT Offline OCR, `UserNotificationListener`, `ReadDirectoryChangesW`, `CM_Get_DevNode_PropertyW` |
| **Async & Networking** | Tokio (2-worker cap), `reqwest` (`rustls-tls`) for LRCLIB, MET Norway Weather, Frankfurter Currency, iCal `.ics`, and optional Gemini API |
| **IPC & Single Instance** | `Local\Neux.SingleInstance` mutex, `WM_COPYDATA` CLI bridge, owner-only `\\.\pipe\neux` named pipe |

### Local Storage & Privacy

All user data stays locally on your machine under `%APPDATA%\Neux` and `%LOCALAPPDATA%\Neux`:

| Path | Purpose |
| :--- | :--- |
| `%APPDATA%\Neux\settings.json` | Atomic JSON configuration (`schemaVersion: 3`) |
| `%APPDATA%\Neux\settings.json.bak` | Previous settings snapshot saved before a backup restore |
| `%APPDATA%\Neux\ai.key.bin` | Windows DPAPI-encrypted Gemini API key (`CryptProtectData`, current-user scope) |
| `%APPDATA%\Neux\data\` | Local JSON stores and caches for Notes, To-dos, Focus, Water, Clipboard history, File Shelf metadata, calendar, weather, and currency |
| `%APPDATA%\Neux\shell_restore.json` | Dock taskbar auto-hide restore backup |
| `%LOCALAPPDATA%\Neux\Shelf\` | File Shelf copies and dropped files |

- **Zero Telemetry:** Neux collects no analytics, crash dumps, or usage metrics.
- **Minimal Network Footprint:** Network requests are only made when you actively use optional online features (LRCLIB lyrics, MET Norway weather, Frankfurter exchange rates, your `.ics` calendar URL, or BYOK Gemini chat/translation).
- **Encrypted Secrets:** Your Gemini API key is never written in plaintext to `settings.json` and cannot be decrypted by other Windows user accounts.
- **Backup & Restore:** Settings → General → *Backup all data…* writes a `.zip` containing `manifest.json`, `settings.json`, and `data/*.json` (notes, to-dos, focus, water, clipboard, shelf, caches). *Restore backup…* validates the archive (format/version, path traversal, symlinks, entry count and 50 MB size limit, JSON) before writing anything, migrates older settings schemas, and keeps existing data files that are not in the archive. API keys (`ai.key.bin`, `ai.openai.key.bin`) and `logs/` are never included.

---

<div align="center">

Built with native Rust craft by **neuxie**.

</div>
