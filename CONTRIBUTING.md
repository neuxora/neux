# Contributing to Neux

Thanks for your interest in Neux. Neux is a Windows-only, pure native Rust desktop suite (Dynamic Island + macOS-style Liquid Glass Dock). Bug reports, fixes, features, and documentation improvements are welcome.

## Prerequisites

- **Windows 10 (1903+) or Windows 11 (x64)**. The app targets Windows only; non-Windows hosts cannot build or run it.
- **Rust stable MSVC toolchain** (`stable-x86_64-pc-windows-msvc`):
  ```powershell
  rustup toolchain install stable-x86_64-pc-windows-msvc
  rustup default stable-x86_64-pc-windows-msvc
  ```
- **Visual Studio Build Tools** with the "Desktop development with C++" workload (MSVC linker and Windows SDK). `build.rs` uses `rc.exe` from the Windows SDK to embed `assets/branding/neux.ico` into the executable.
- **Optional — Inno Setup 6** for packaging the installer:
  ```powershell
  winget install -e --id JRSoftware.InnoSetup
  ```

## Build and Test

Run commands from the repository root in PowerShell.

```powershell
# Run the full workspace unit test suite (671 tests)
cargo test --workspace

# Build the optimized release binary (target\release\neux.exe)
cargo build --release

# (Optional) Build dist\Neux-Setup-<version>.exe and dist\neux.exe with SHA-256 hashes
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

- `scripts\build-installer.ps1` reads the version from `Cargo.toml`, runs `cargo test` and `cargo build --release`, compiles `installer\neux.iss` with Inno Setup 6 (`ISCC.exe`), copies the portable binary to `dist\`, and prints each artifact's size and SHA-256. Pass `-SkipBuild` to reuse an existing `target\release\neux.exe`.
- The workspace has three crates: the root `neux` binary, `crates/neux-dock`, and `crates/neux-glass-wgpu`. The test suite currently contains 677 test functions (486 in `src\`, 179 in `crates\neux-dock` — 177 unit plus 2 integration tests — and 12 in `crates\neux-glass-wgpu`); `cargo test --workspace` runs 671 of them (6 ignored by default).
- The visual QA tests are ignored by default. Run the Dock one explicitly on a Windows machine with a DX12-capable GPU:
  ```powershell
  cargo test -p neux-dock --test visual_qa_popups -- --ignored --nocapture
  ```
  It renders the Dock popups to PNG files in the `OUT_DIR` constant defined in `crates\neux-dock\tests\visual_qa_popups.rs`.

## Commit Conventions

Neux follows [Conventional Commits](https://www.conventionalcommits.org/):

- `feat(scope): ...` — new feature or user-visible capability.
- `fix(scope): ...` — bug fix.
- `chore(release): vX.Y.Z — <summary>` — release commits.
- `docs: ...` — documentation-only changes.

Examples from the repository history:

```text
feat(updater): add GitHub Releases auto-updater and bump to v1.0.1
fix(launchpad): hide cell selection background until hover or keyboard nav
feat(fonts): add bundled Plus Jakarta Sans option alongside default Geist
feat(onboarding): first-run welcome window with quick setup
```

Keep the summary in the imperative mood and concise. Use a scope that matches the area you touched (for example `updater`, `dock`, `launchpad`, `fonts`, `capture`, `notch`, `settings`, `render`, `platform`). Keep commits focused, and do not commit build artifacts such as `target\` or `dist\`.

## Opening a Pull Request

1. Branch from `main` (for example `feat/dock-something` or `fix/updater-something`).
2. Keep each pull request focused on one topic and avoid unrelated formatting or refactoring changes.
3. Run `cargo test --workspace` and `cargo build --release` before opening the pull request.
4. Open the pull request against `main` with a clear description of what changed and why. Link related issues when applicable.
5. For UI changes, include before/after screenshots or a short recording.
6. Make sure no secrets, API keys, personal file paths, or generated binaries are included.

## Reporting Bugs

Open an issue at [github.com/neuxora/neux/issues](https://github.com/neuxora/neux/issues) and include:

- The Neux version (visible in **Settings → About**).
- Your Windows version and build number (for example from `winver`).
- Steps to reproduce the problem.
- What you expected to happen and what actually happened.
- Relevant screenshots, logs, or error messages.

Neux has no telemetry, so the details you provide are the only diagnostic information available. Remove secrets (Gemini API keys, private calendar URLs, personal file paths) before posting. For security-sensitive reports, avoid publishing exploit details in a public issue; contact the maintainer through GitHub first.

## License

By contributing, you agree that your contributions are licensed under the MIT License. See [LICENSE](LICENSE).
