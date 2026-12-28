# Changelog

All notable changes to Neux are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.5.4] - 2026-12-29

### Added

- **Discord Call Mode** in Settings → Media, off by default. During a Discord call, music and videos get quieter, and quieter still while friends speak. A slider sets the balance between music and Discord.
- App notifications can wait during a call and come back as one summary after it.
- The Notch can show the call time and a mute button, and warns when you talk while muted. The button presses `Ctrl+Shift+M`, which has to be set as Toggle Mute in Discord → Keybinds.

### Changed

- Neux gives memory back to Windows after 20 seconds without use and fetches it again when the pointer reaches the Notch, the Dock, or the menu bar. On the test PC, Task Manager shows about 14 MB while idle instead of 95 MB or more.
- Launchpad and Spotlight open faster: on the test PC the first frame comes after about 65 ms instead of 113 ms, and 45 ms instead of 180 ms.

### Fixed

- Memory no longer grows, up to 1 GB, while the Dock skips frames.
- Lyrics and the current song show up again while Discord is in a call.
- The profile photo and the picture of the Photo & GIF widget survive a restart, also when the original file is moved or deleted.

## [1.5.3] - 2026-12-26

### Added

- **Spotlight suggestions**: an empty search shows the apps you use most, and results you often open rank higher.
- **Spotlight commands**: `timer 10 min tea`, `note buy coffee`, `mute`, and `dark mode`, plus YouTube, GitHub, and Google Maps searches with `yt`, `gh`, and `maps`. Any other text can be searched on the web.
- Spotlight finds names that are not typed exactly, switches to open windows, and filters files by type, such as `pdf report` or `folder work`.
- The Spotlight search field has a movable caret, select all, paste, and Tab to complete.
- Launchpad and Spotlight list Microsoft Store apps.

### Changed

- The Notch uses less CPU: lyric lines slide at 60 fps instead of 120, and the idle mascot draws fewer frames between blinks and glances.
- Typing in the Launchpad search bar is animated.
- Launchpad hides shortcuts to documents, web pages, and folders.

### Fixed

- Opening Spotlight no longer shows an auto-hidden Dock, and the panel no longer blinks out while you type.
- WPF apps such as Fishstrap no longer crash while Neux handles the system tray.

## [1.5.2] - 2026-12-26

### Changed

- The right-click menu in Launchpad and the tooltips in popups are Liquid Glass panels with their own shadow.
- Cards on the glass Notch have a lit edge.
- The Settings, onboarding, and update windows have lit card edges, and their light glass is clearer.
- The Notch and the Dock share one default accent, `#0A84FF`. Settings that still use an old default move to it; other colors stay.

### Fixed

- Progress bars in widget popups are easier to see on light desktops.
## [1.5.1] - 2026-12-26

### Added

- **Settings → Menu Bar**: a tab with a live preview, where the menu bar can have its own theme instead of the Dock's.

### Changed

- The menu bar's switches moved from **Settings → Dock** to **Settings → Menu Bar**.
- **Alt+Tab Switcher** works with the Dock off.

### Fixed

- Alt+Tab no longer brings out an auto-hidden Dock.

## [1.5.0] - 2026-12-25

### Added

- **Menu bar along the top edge**: the active app and its menus on the left; tray apps, battery, Wi-Fi, Spotlight, Control Center, and the clock on the right. It works with the Dock off and leaves room for the Notch. Off by default: turn it on in **Settings → Dock → Show menu bar**.
- The menu bar shows the icon of the active app, and the Neux mark on the desktop. Icons swell while their popup opens, and popups grow out of the item that opened them.
- **Full-screen Launchpad**: pages of app icons over a blurred desktop, with search on top and page dots below. Folders are Liquid Glass.
- A battery panel in the menu bar.
- Switches to hide Calendar and Control Center from the Dock.

### Changed

- **Spotlight** opens as just the search bar, groups results under a Top Hit, ranks apps before settings, shows real icons, and completes the name while you type.
- Tray icons moved from Control Center to a grid in the menu bar. They pass real clicks to their apps, also with the Dock off.
- The menu bar and the Dock slide out of the screen for fullscreen apps and back.
- **Smoother Settings**: scrolling and animations draw one frame per display refresh, and the Notch no longer holds them up.

### Fixed

- The audio-reactive Dock works: a small equalizer on the media icon and a rim that glows with the music.
- The first scroll in Settings after a pause no longer jumps.
- Spotlight reliably takes the keyboard focus when it opens.

## [1.4.1] - 2026-12-25

### Changed

- **Lower memory use**: the Dock no longer reserves 30 MB of RAM and 30 MB of video memory it never used.
- **Lower CPU use**: the Notch draws at about 30 fps while only the compact equalizer or mascot moves. The equalizer and music pulse no longer hold it at 120 fps. Transitions still run at 120 fps.
- The Notch stops drawing while a fullscreen app hides it, even when music plays.
- Launchpad icons and album covers are no longer copied on every frame.

### Fixed

- Clicks along the bottom edge of the screen reach the window there. An invisible Neux tray window could cover the taskbar area and swallow them.
- The auto-hidden Dock comes out only after the cursor rests for a moment on the edge in front of the Dock. Screen corners and clicks on the edge no longer trigger it.
- Dock glass no longer turns neon when "Hide from screenshots" is off.
- Lyrics in the compact Notch no longer hold it at 60 fps while music plays.

## [1.4.0] - 2026-12-24

### Added

- **Liquid Glass theme for the Dock**: clear glass with edge refraction for the bar, every popup, Launchpad, Spotlight, and Control Center. Text turns dark over a bright desktop and light over a dark one.
- **Neux Alt+Tab**: a grid with one live thumbnail per window in most-recently-used order, on the monitor under the cursor. Native Alt+Tab still works when the switcher is off.
- New Dock window previews with larger thumbnails that spring open and fade out.
- The Notch slides through the top edge of the screen when it hides, returns, and starts.
- Tooltips on the reminder, OCR, and screenshot card buttons.

### Changed

- **Notch glass matches the Dock**: it reads the desktop behind it and picks light or dark text, and stays clear over light windows. Ask Neux, the audio picker, and the page switcher use the same glass.
- **Dock music player**: larger, with long lyrics, titles, artists, and albums wrapped instead of cut off. The pop-out player uses live glass that follows what is behind it, and an open player resizes when lyrics arrive late.
- Notch pages, Dock popups, Settings, onboarding, and the update window share calmer layouts: soft borderless groups, larger type, sentence-case labels, and one coloured primary action per view.
- Notch alert cards have new motion: the sun or moon rises into the prayer card, the battery fills while its ring sweeps, Bluetooth and Wi-Fi draw themselves in, and the reminder bell rings twice. All of it follows reduced motion.
- Text symbols on the Notch and Dock (arrows, chevrons, close marks) are now drawn as icons, and Notch card buttons are icons.
- Quit Neux stays neutral and turns red only while asking for confirmation. Weather range bars share one weekly scale.

### Fixed

- Dock icons no longer turn into white squares when the texture cache is full.
- The QR code, page switcher, and audio picker are readable in the light Notch theme.
- Notch pages no longer overprint each other while switching.

## [1.3.2] - 2026-12-22

### Added

- Offline Kanji → Romaji readings via an embedded IPADIC-derived table (`src/services/kanji_table.zip`, 138,075 entries) loaded lazily with the existing `zip` crate and no new dependencies. `romanize_japanese()` now produces full Hepburn romaji for Kanji + Kana lines (`夜に駆ける` → `yorunikakeru`, `日本語` → `nihongo`), with a safe fallback to kana-only if the table fails to load.
- NAIST/ICOT license notice for the embedded reading table in `THIRD-PARTY-NOTICES.md` and a credit row in **Settings → About** (English and Bahasa Indonesia).

### Changed

- Expanded notch lyrics column shows two lines (current + next) at normal text sizes when romaji secondaries are present (Japanese/Korean): current `Title` + romaji `Caption`, next `Body` + romaji `Caption`, with an adjusted panel height (`MUSIC_LYRIC_EXTRA` 40 → 20; plain fallback keeps 40).
- Compact lyrics shows the romaji line when display mode is `Both` (`primary · secondary`), and the **Line order** segmented control width now fits its labels.
- Performance: cached text layout/measure, Liquid Glass gradient brushes, and squircle geometry in the compositor; debounced animation safety timer; shared stroke and text caches in settings, onboarding, and update popup; Dock 30 Hz audio ticks now send lightweight audio level and progress instead of rebuilding full media/LRC/album art, and skip palette extraction/LRC parsing when unchanged. Measured on Xarr: expanded lyrics frame time −44%, compact lyrics −31%, settings render −42%, idle mascot CPU −15%.

### Fixed

- Dock LRC now honors **Show lyrics** (clears when off, no stale lines from the previous track, and updates when the toggle or display mode changes).
- Lyrics display mode now works consistently with **Show lyrics** on or off.

### Removed

- Removed the per-track `−100 ms` / `+100 ms` / `Reset` offset chips from the expanded notch lyrics column. The **Settings → Media → Lyrics** offset slider and Reset remain, and per-track offsets in settings still apply.

## [1.3.1] - 2026-12-22

### Added

- Lyrics section in **Settings → Media**: display mode (`Original`, `Romaji`, `Both`), per-language Japanese/Korean toggles, line order, global sync offset (`−3000..+3000 ms` with Reset), strict duration matching with tolerance (`±5 s`), unsynced plain-lyrics fallback, and romaji opacity.
- Offline Japanese kana → Hepburn romaji and Korean Hangul → Revised Romanization, preserving per-line timestamps. Japanese Kanji readings are not romanized yet: kana segments are converted and Kanji is passed through as-is.
- Per-track lyrics offset override (`±100 ms` and `Reset` chips in the expanded Music lyrics column), with detached Dock lyrics following the selected display mode and offset.

### Changed

- YouTube Music metadata normalization strips `- Topic`, `VEVO`, `(Official Audio/Video/MV)`, `[M/V]`, `Lyrics`, `HD`, `4K`, `Live`/`Cover` tags, and `feat.`/`ft.`, tries both `Artist – Title` and `Title – Artist` orientations, and uses a 6-tier LRCLIB fallback with duration-aware strict matching (default on, `±5 s`) so noisy titles resolve the right song or a clean empty state.
- Lyrics cache keys now use normalized track metadata; stale async responses are rejected via a request-id guard, and lyrics refetch when strict matching, tolerance, or `showLyrics` changes.

### Fixed

- Stray non-ASCII string-slicing panics across LRCLIB startup (multibyte artist names), LRC timestamps, iCal `BYDAY`, and hex theme parsing (included in the v1.3.0 release build).
- Onboarding closed via `WM_CLOSE` or the taskbar now marks `onboardingDone`; the launch-at-startup toggle only persists on success; backups skip and ignore leftover `*.tmp` files so backups made after a crash restore cleanly; Dock Spotlight settings search follows the UI language; the visual QA test output directory is portable via `NEUX_VISUAL_QA_DIR` (included in the v1.3.0 release build).

## [1.3.0] - 2026-12-22

### Added

- Ask Neux multi-provider support: Gemini (BYOK), local Ollama, and OpenAI-compatible endpoints with streamed responses.
- Spotlight unit conversion (length, mass, temperature, data, and time) and Settings search results that open the matching section.
- Local API v2 and CLI commands for `timer`, `page`, `settings`, `notify`, and `ping`, with matching named-pipe payloads.
- Portable Dock theme export/import as JSON (`neux-theme.json`) in Settings.
- Full zip backup and restore of settings and `data/*.json`, with archive validation, settings schema migration, and exclusion of API keys and logs.
- Settings keyboard navigation (`Tab`, arrow keys, `Enter`, `Space`) and Windows High Contrast palette support.
- English and Bahasa Indonesia localization across the Settings window, tray menu, system HUD/popups, and update popup.
- First-run onboarding window with Welcome, Quick setup, and Done steps, reopenable from Settings → About.
- Rotating file logs (`%APPDATA%\Neux\logs\neux.log`), a global crash handler with crash reports, and a redacted diagnostics export.
- Update integrity verification using SHA-256 release asset digests and Windows Authenticode signatures (`WinVerifyTrust`).
- MIT license, CHANGELOG, CONTRIBUTING, and ARCHITECTURE documentation.
- Windows CI and tag-driven release workflows.
- Idle benchmark script (`scripts/bench-idle.ps1`) and hardened unit tests for store, Local API, activities, and QR share.

### Changed

- Split `crates/neux-dock/src/runtime.rs` into cohesive submodules under `runtime/`.
- Split `main.rs` `win_app` code into cohesive submodules under `src/win_app/`.

### Fixed

- Calendar month grid no longer relies on a runtime `expect` for invalid dates.
- Dock no longer re-hides the taskbar after a crash restore, and diagnostics redact user file paths.

## [1.2.5] - 2026-12-20

### Added

- Full Mascot Idle Dynamic Island mode with expressive glowing eyes, blinking, cursor gaze tracking, hover arcs, Focus/Sleepy moods, and Sparkle/Surprised reactions.
- Ask Neuxie animated mascot avatar inside the Ask Neux input field, reacting to Ready, Typing, Thinking/Translating, Reply, and Error states.
- Hybrid Windows volume and brightness OSD suppression: WASAPI volume key interception with configurable `2% / 4% / 5%` steps, external volume change detection via `IAudioEndpointVolumeCallback`, native Windows 10/11 brightness and fallback OSD hiding via `SetWinEventHook`, and fullscreen HUD peeks.
- 6-mode Live Notch Hero Preview in Settings → Notch (`Idle`, `Mascot`, `Music`, `HUD`, `Popup`, `Activity`).

## [1.2.4] - 2026-12-18

### Added

- Bundled Plus Jakarta Sans font option alongside the default Geist font.

### Fixed

- Launchpad cell selection background is now hidden until hover or keyboard navigation.

## [1.2.3] - 2026-12-18

### Fixed

- Windows updater helper no longer fails with `ERROR_INVALID_PARAMETER` (87) from combining `DETACHED_PROCESS` with `CREATE_NO_WINDOW`.
- Fixed `WM_DESTROY` zombie exit.

## [1.2.2] - 2026-12-18

### Added

- Live App Font switcher in Settings.
- Unified bundled Geist font across all laptops.

## [1.2.1] - 2026-12-18

### Added

- Native Liquid Glass Update Available popup with release notes, download progress, and Skip/Later/Update Now actions.

### Fixed

- Bulletproof detached relaunch for the updater helper.

## [1.2.0] - 2026-12-18

### Added

- Settings Hero Previews.
- Control Center Wi-Fi, Bluetooth, Media, and Power controls.
- Launchpad Folders.
- Notch Themes.

### Changed

- Performance improvements.

## [1.1.4] - 2026-12-18

### Added

- Fast hybrid Spotlight with `Ctrl+Space` shortcut.
- Auto-hide taskbar restore.
- Startup auto-update.
- Clean Notch privacy UI.

## [1.1.3] - 2026-12-17

### Added

- Floating right-click menu in Launchpad.
- Persistent unlimited pins, drag reorder, A-Z headers, and Quick Folders in Launchpad.

## [1.1.2] - 2026-12-17

### Added

- Hide Notch and Dock overlays from screenshots with a live Settings toggle.

## [1.1.1] - 2026-12-17

### Fixed

- Startup taskbar hiding.
- Locked 3-zone Dock app ordering.
- Clean Windows shutdown.

## [1.1.0] - 2026-12-17

### Changed

- macOS Sequoia Liquid Glass Dock promoted to Stable GA.

## [1.1.0-beta.1] - 2026-12-16

### Added

- macOS Sequoia Liquid Glass Dock.
- `Shell_TrayWnd` system tray proxy.
- CPU/RAM optimizations.

## [1.0.9] - 2026-12-17

### Added

- macOS Sequoia Liquid Glass Dock.
- `Shell_TrayWnd` system tray proxy.

### Changed

- CPU/RAM optimizations.

## [1.0.8] - 2026-12-17

### Added

- 7-tab Liquid Glass Settings window.
- Native Browse pickers.
- Dock configuration schema.

## [1.0.7] - 2026-12-17

### Changed

- Music vertical alignment, spring polish, weather, and fullscreen refinements.

## [1.0.6] - 2026-12-17

### Fixed

- Notch `ResizeBuffers` fix.

### Changed

- Settings polish and updated README.

## [1.0.5] - 2026-12-16

### Added

- Beta update channel with SemVer pre-release support.

## [1.0.4] - 2026-12-16

### Changed

- Default active slides limited to 4 core pages.
- Settings schema v2 migration.

## [1.0.3] - 2026-12-16

### Fixed

- Silent auto-updater race.
- Inno Setup `AppMutex` abort.

## [1.0.2] - 2026-12-16

### Changed

- Compact lyric notch width updates in real time.

## [1.0.1] - 2026-12-16

### Added

- GitHub Releases auto-updater.

### Changed

- Cleaned up `.gitignore` for Rust builds.

## [1.0.0] - 2026-12-16

### Added

- Initial Neux release: pure native Rust Windows Dynamic Island with native Settings window, expanded pages, Quick Tools (Ask Neux, Smart OCR, Eyedropper, Quick Mirror, Caffeine), and per-user Inno Setup installer.
- Comprehensive English README and live showcase screenshots.
- Pure-Rust QR encoder and ephemeral LAN file share server.
- Shortcuts Control Center page and Settings customization.
- Dedicated Preview tab with colored iOS icon badges.
- Celestial Liquid Glass Prayer Time Card.
- iOS 26 Liquid Glass Floating Dock page indicator.
- SF Symbols-style Direct2D vector icons and symbol animations.
- Rebrand to Neux with `%APPDATA%\Neux` migration from legacy XarrIsland.
- Runtime thread, idle polling, iCal dedup, Direct2D brush allocation, and GPU cache optimizations.

[Unreleased]: https://github.com/neuxora/neux/compare/v1.5.4...HEAD
[1.5.4]: https://github.com/neuxora/neux/releases/tag/v1.5.4
[1.5.3]: https://github.com/neuxora/neux/releases/tag/v1.5.3
[1.5.2]: https://github.com/neuxora/neux/releases/tag/v1.5.2
[1.5.1]: https://github.com/neuxora/neux/releases/tag/v1.5.1
[1.5.0]: https://github.com/neuxora/neux/releases/tag/v1.5.0
[1.4.1]: https://github.com/neuxora/neux/releases/tag/v1.4.1
[1.4.0]: https://github.com/neuxora/neux/releases/tag/v1.4.0
[1.3.2]: https://github.com/neuxora/neux/releases/tag/v1.3.2
[1.3.1]: https://github.com/neuxora/neux/releases/tag/v1.3.1
[1.3.0]: https://github.com/neuxora/neux/releases/tag/v1.3.0
[1.2.5]: https://github.com/neuxora/neux/releases/tag/v1.2.5
[1.2.4]: https://github.com/neuxora/neux/releases/tag/v1.2.4
[1.2.3]: https://github.com/neuxora/neux/releases/tag/v1.2.3
[1.2.2]: https://github.com/neuxora/neux/releases/tag/v1.2.2
[1.2.1]: https://github.com/neuxora/neux/releases/tag/v1.2.1
[1.2.0]: https://github.com/neuxora/neux/releases/tag/v1.2.0
[1.1.4]: https://github.com/neuxora/neux/releases/tag/v1.1.4
[1.1.3]: https://github.com/neuxora/neux/releases/tag/v1.1.3
[1.1.2]: https://github.com/neuxora/neux/releases/tag/v1.1.2
[1.1.1]: https://github.com/neuxora/neux/releases/tag/v1.1.1
[1.1.0]: https://github.com/neuxora/neux/releases/tag/v1.1.0
[1.1.0-beta.1]: https://github.com/neuxora/neux/releases/tag/v1.1.0-beta.1
[1.0.9]: https://github.com/neuxora/neux/releases/tag/v1.0.9
[1.0.8]: https://github.com/neuxora/neux/releases/tag/v1.0.8
[1.0.7]: https://github.com/neuxora/neux/releases/tag/v1.0.7
[1.0.6]: https://github.com/neuxora/neux/releases/tag/v1.0.6
[1.0.5]: https://github.com/neuxora/neux/releases/tag/v1.0.5
[1.0.4]: https://github.com/neuxora/neux/releases/tag/v1.0.4
[1.0.3]: https://github.com/neuxora/neux/releases/tag/v1.0.3
[1.0.2]: https://github.com/neuxora/neux/releases/tag/v1.0.2
[1.0.1]: https://github.com/neuxora/neux/releases/tag/v1.0.1
[1.0.0]: https://github.com/neuxora/neux/releases/tag/v1.0.0
