# Builds and starts Mailstash in target\testlauf, where its settings and test files live.
#   start.ps1             the app
#   start.ps1 -Simulate   on invented mails
#   start.ps1 -NoBuild    without building first
param(
    [switch]$Simulate,
    [switch]$NoBuild
)
$root = Split-Path $PSScriptRoot
$program = Join-Path $root 'target\debug\mailstash.exe'

if (-not $NoBuild) {
    # A running program cannot be overwritten. It is not ended from here: it may hold open jobs.
    if (Get-Process mailstash -ErrorAction SilentlyContinue | Where-Object Path -eq $program) {
        'Mailstash is still running: close it first, or use -NoBuild.'
        exit 1
    }
    Set-Location $root
    $output = cmd /c 'cargo build -p mailstash 2>&1'
    if ($LASTEXITCODE -ne 0) {
        'FAILED build'
        $output | Select-Object -Last 30
        exit 1
    }
}

$folder = Join-Path $root 'target\testlauf'
New-Item -ItemType Directory -Force $folder | Out-Null
Set-Location $folder
if ($Simulate) { & $program --simulate_mails } else { & $program }
