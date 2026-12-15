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

## Local API

Off by default; enable Settings > General > Local API and restart. XarrIsland then serves the named pipe
`\\.\pipe\xarrisland` (current user only, no remote clients). Send one JSON object per line (max 4 KiB);
each line is answered with `ok` or `error: <reason>`.

```
{"type":"activity","id":"build","label":"cargo build","value":40,"done":false,"fail":false,"clear":false}
{"type":"notify","title":"Hello","body":"From a script"}
```

```powershell
$p = New-Object System.IO.Pipes.NamedPipeClientStream('.', 'xarrisland', 'InOut')
$p.Connect(2000)
$w = New-Object System.IO.StreamWriter($p); $w.AutoFlush = $true
$r = New-Object System.IO.StreamReader($p)
$w.WriteLine('{"type":"notify","title":"Hello","body":"From PowerShell"}')
$r.ReadLine()   # ok
$p.Dispose()
```

```python
import json
with open(r'\\.\pipe\xarrisland', 'r+b', buffering=0) as f:
    f.write((json.dumps({"type": "notify", "title": "Hello", "body": "From Python"}) + "\n").encode())
    print(f.readline().decode().strip())  # ok
```
