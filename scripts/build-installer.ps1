<#
.SYNOPSIS
    Builds Neux release binary and packages the Inno Setup 6 per-user installer.
.PARAMETER SkipBuild
    Skip cargo test and cargo build --release, using the existing target\release\neux.exe.
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$CargoTomlPath = Join-Path $RepoRoot "Cargo.toml"
$CargoText = Get-Content -Path $CargoTomlPath -Raw
if ($CargoText -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not parse package version from $CargoTomlPath"
}
$AppVersion = $Matches[1]
$IssPath = Join-Path $RepoRoot "installer\neux.iss"
$ReleaseExe = Join-Path $RepoRoot "target\release\neux.exe"
$DistDir = Join-Path $RepoRoot "dist"
$DistExe = Join-Path $DistDir "neux.exe"
$DistInstaller = Join-Path $DistDir "Neux-Setup-$AppVersion.exe"

Push-Location $RepoRoot
try {
    Write-Host "[1/4] Stopping any running neux.exe..." -ForegroundColor Cyan
    cmd /c "taskkill /IM neux.exe /F >nul 2>&1"
    $global:LASTEXITCODE = 0

    if (-not $SkipBuild) {
        Write-Host "[2/4] Running cargo test and cargo build --release..." -ForegroundColor Cyan
        & cargo test
        if ($LASTEXITCODE -ne 0) {
            throw "cargo test failed with exit code $LASTEXITCODE"
        }

        & cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed with exit code $LASTEXITCODE"
        }
    } else {
        Write-Host "[2/4] Skipping cargo build (-SkipBuild specified)." -ForegroundColor Yellow
    }

    if (-not (Test-Path $ReleaseExe)) {
        throw "Release binary not found at $ReleaseExe"
    }

    Write-Host "[3/4] Locating Inno Setup 6 compiler (ISCC.exe)..." -ForegroundColor Cyan
    $IsccPath = $null
    $CmdIscc = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($CmdIscc -and $CmdIscc.Source -and (Test-Path $CmdIscc.Source)) {
        $IsccPath = $CmdIscc.Source
    } else {
        $CandidatePaths = @(
            "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
            (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
        )
        foreach ($Candidate in $CandidatePaths) {
            if ($Candidate -and (Test-Path $Candidate)) {
                $IsccPath = $Candidate
                break
            }
        }
    }

    if (-not $IsccPath) {
        throw "ISCC.exe not found in PATH, C:\Program Files (x86)\Inno Setup 6\, or %LOCALAPPDATA%\Programs\Inno Setup 6\. Install via: winget install -e --id JRSoftware.InnoSetup"
    }

    Write-Host "Using ISCC: $IsccPath" -ForegroundColor DarkGray
    if (-not (Test-Path $DistDir)) {
        New-Item -ItemType Directory -Path $DistDir | Out-Null
    }

    Write-Host "[4/4] Compiling installer (v$AppVersion) and copying portable binary..." -ForegroundColor Cyan
    & $IsccPath "/DMyAppVersion=$AppVersion" $IssPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }

    Copy-Item -Path $ReleaseExe -Destination $DistExe -Force

    Write-Host ""
    Write-Host "Build artifacts:" -ForegroundColor Green
    foreach ($Artifact in @($DistInstaller, $DistExe)) {
        if (-not (Test-Path $Artifact)) {
            throw "Expected artifact missing: $Artifact"
        }
        $Item = Get-Item $Artifact
        $Hash = (Get-FileHash -Path $Artifact -Algorithm SHA256).Hash
        $SizeMB = [Math]::Round($Item.Length / 1MB, 2)
        Write-Host ("  {0}" -f $Item.Name)
        Write-Host ("    Size   : {0:N0} bytes ({1} MB)" -f $Item.Length, $SizeMB)
        Write-Host ("    SHA-256: {0}" -f $Hash)
    }
}
finally {
    Pop-Location
}
