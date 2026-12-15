# XarrIsland

Pure native Rust Dynamic Island overlay for Windows. See `AGENTS.md` for build instructions.

## Live Activities

Push progress to the running island from any script (Settings > General > Live Activities, on by default):

```
xarrisland.exe activity --id <id> --label <text> [--value 0-100] [--done] [--fail] [--clear]
```

Without `--value` the ring spins. `--done` shows a green check, `--fail` a red cross; both disappear after 4 s.
Running entries with no update for 10 minutes are dropped. Exit code is 1 when XarrIsland is not running.

```powershell
$x = "D:\XarrIsland\target\release\xarrisland.exe"
& $x activity --id build --label "cargo build"
cargo build
if ($LASTEXITCODE -eq 0) { & $x activity --id build --label "Build done" --done }
else { & $x activity --id build --label "Build failed" --fail }
```
