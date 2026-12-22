<#
.SYNOPSIS
    Measures idle CPU and memory usage of the Neux desktop process.

.DESCRIPTION
    Samples a running process once per second for a fixed duration and reports
    average and maximum CPU usage (percent of total logical processor capacity)
    plus average and maximum working set and private memory (MB).

    If the process is not running and -ExePath is supplied, the script launches
    it and stops it again when sampling finishes. A process that was already
    running is never stopped.

.PARAMETER Seconds
    Sampling duration in seconds. Default: 30.

.PARAMETER ProcessName
    Process name to measure, with or without .exe. Default: neux.

.PARAMETER ExePath
    Optional path to neux.exe. Used to launch the app when it is not running.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/bench-idle.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/bench-idle.ps1 -Seconds 60 -ProcessName neux

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/bench-idle.ps1 -Seconds 20 -ExePath .\target\release\neux.exe
#>
[CmdletBinding()]
param(
    [ValidateRange(1, 86400)]
    [int]$Seconds = 30,

    [ValidateNotNullOrEmpty()]
    [string]$ProcessName = 'neux',

    [string]$ExePath = ''
)

$ErrorActionPreference = 'Stop'
$invariant = [System.Globalization.CultureInfo]::InvariantCulture

function Stop-WithError {
    param([string]$Message)
    [Console]::Error.WriteLine("bench-idle: $Message")
    exit 1
}

function Format-Metric {
    param(
        [double]$Value,
        [string]$Format = '0.00'
    )
    return $Value.ToString($Format, $invariant)
}

$cleanName = $ProcessName.Trim()
if ($cleanName.EndsWith('.exe', [System.StringComparison]::OrdinalIgnoreCase)) {
    $cleanName = $cleanName.Substring(0, $cleanName.Length - 4)
}
if ([string]::IsNullOrWhiteSpace($cleanName)) {
    Stop-WithError 'ProcessName must not be empty.'
}

$launched = $false
$resolvedExe = ''
$proc = $null
$found = @(Get-Process -Name $cleanName -ErrorAction SilentlyContinue)

if ($found.Count -gt 0) {
    $proc = $found[0]
} elseif (-not [string]::IsNullOrWhiteSpace($ExePath)) {
    if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
        Stop-WithError "Executable not found: $ExePath"
    }
    $resolvedExe = (Resolve-Path -LiteralPath $ExePath).Path
    try {
        $proc = Start-Process -FilePath $resolvedExe -PassThru -ErrorAction Stop
    } catch {
        Stop-WithError "Failed to launch ${resolvedExe}: $($_.Exception.Message)"
    }
    $launched = $true
    Start-Sleep -Milliseconds 750
} else {
    Stop-WithError "Process '$cleanName' is not running. Pass -ExePath to launch it."
}

$logical = [Environment]::ProcessorCount
if ($logical -lt 1) {
    $logical = 1
}

$cpuSamples = New-Object System.Collections.Generic.List[double]
$wsSamples = New-Object System.Collections.Generic.List[double]
$pmSamples = New-Object System.Collections.Generic.List[double]
$totalCpuDelta = 0.0
$totalElapsed = 0.0
$maxCpu = 0.0
$errorMessage = $null
$stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$prevCpu = 0.0
$prevTime = 0.0

try {
    try {
        $proc.Refresh()
    } catch {
        $errorMessage = "Process '$cleanName' (PID $($proc.Id)) exited before sampling started."
    }

    if (-not $errorMessage) {
        if ($proc.HasExited) {
            $errorMessage = "Process '$cleanName' (PID $($proc.Id)) exited before sampling started."
        } else {
            $prevCpu = $proc.TotalProcessorTime.TotalSeconds
            $prevTime = $stopwatch.Elapsed.TotalSeconds

            for ($i = 0; $i -lt $Seconds; $i++) {
                Start-Sleep -Milliseconds 1000
                try {
                    $proc.Refresh()
                } catch {
                    $errorMessage = "Process '$cleanName' (PID $($proc.Id)) exited during sampling."
                    break
                }
                if ($proc.HasExited) {
                    $errorMessage = "Process '$cleanName' (PID $($proc.Id)) exited during sampling."
                    break
                }

                $now = $stopwatch.Elapsed.TotalSeconds
                $cpu = $proc.TotalProcessorTime.TotalSeconds
                $dt = $now - $prevTime
                if ($dt -le 0) {
                    $dt = 0.001
                }
                $delta = $cpu - $prevCpu
                if ($delta -lt 0) {
                    $delta = 0.0
                }

                $cpuPct = ($delta / ($dt * $logical)) * 100.0
                $cpuSamples.Add($cpuPct)
                $wsSamples.Add($proc.WorkingSet64 / 1MB)
                $pmSamples.Add($proc.PrivateMemorySize64 / 1MB)
                $totalCpuDelta += $delta
                $totalElapsed += $dt
                if ($cpuPct -gt $maxCpu) {
                    $maxCpu = $cpuPct
                }

                $prevCpu = $cpu
                $prevTime = $now
            }
        }
    }
} finally {
    if ($launched -and $null -ne $proc) {
        try {
            if (-not $proc.HasExited) {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {
            # Best-effort cleanup of the process this script launched.
        }
    }
}

if ($errorMessage) {
    Stop-WithError $errorMessage
}
if ($cpuSamples.Count -eq 0) {
    Stop-WithError 'No samples were collected.'
}

$avgCpu = 0.0
if ($totalElapsed -gt 0) {
    $avgCpu = ($totalCpuDelta / ($totalElapsed * $logical)) * 100.0
}

$wsSum = 0.0
$wsMax = 0.0
$pmSum = 0.0
$pmMax = 0.0
for ($i = 0; $i -lt $wsSamples.Count; $i++) {
    $ws = $wsSamples[$i]
    $pm = $pmSamples[$i]
    $wsSum += $ws
    $pmSum += $pm
    if ($ws -gt $wsMax) {
        $wsMax = $ws
    }
    if ($pm -gt $pmMax) {
        $pmMax = $pm
    }
}
$sampleCount = $wsSamples.Count
$wsAvg = $wsSum / $sampleCount
$pmAvg = $pmSum / $sampleCount

Write-Host 'Neux idle benchmark'
Write-Host ("  Process:                  {0} (PID {1})" -f $cleanName, $proc.Id)
if ($found.Count -gt 1) {
    Write-Host ("  Note:                     {0} matching processes; measured PID {1}" -f $found.Count, $proc.Id)
}
if ($launched) {
    Write-Host ("  Launched:                 {0} (stopped after sampling)" -f $resolvedExe)
}
Write-Host ("  Logical CPUs:             {0}" -f $logical)
Write-Host ("  Duration:                 {0} s ({1} samples)" -f (Format-Metric $stopwatch.Elapsed.TotalSeconds '0.0'), $sampleCount)
Write-Host ("  CPU avg / max:            {0} % / {1} %" -f (Format-Metric $avgCpu), (Format-Metric $maxCpu))
Write-Host ("  Working set avg / max:    {0} MB / {1} MB" -f (Format-Metric $wsAvg), (Format-Metric $wsMax))
Write-Host ("  Private memory avg / max: {0} MB / {1} MB" -f (Format-Metric $pmAvg), (Format-Metric $pmMax))
exit 0
