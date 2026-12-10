# MCUDeck Windows Installer
# Usage: irm https://mcudeck.vercel.app/install.ps1 | iex
$ErrorActionPreference = "Stop"

$InstallDir = Join-Path $env:USERPROFILE ".local\bin"
$ExePath    = Join-Path $InstallDir "mcudeck.exe"
$Url        = "https://github.com/AryaKhaslana/mcudeck/releases/latest/download/mcudeck-windows-x86_64.exe"

Write-Host "[mcudeck] Creating $InstallDir ..."
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

Write-Host "[mcudeck] Downloading latest Windows binary..."
Invoke-WebRequest -Uri $Url -OutFile $ExePath -UseBasicParsing

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not $UserPath) { $UserPath = "" }
$Parts = $UserPath -split ";" | Where-Object { $_ -ne "" }
if ($Parts -notcontains $InstallDir) {
    $NewPath = ($Parts + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$env:Path;$InstallDir"
    Write-Host "[mcudeck] Added $InstallDir to User PATH."
} else {
    Write-Host "[mcudeck] $InstallDir is already in User PATH."
}

Write-Host ""
& $ExePath --version
& $ExePath doctor
Write-Host ""
Write-Host "[mcudeck] Done! Open a new terminal and try:"
Write-Host "  mcudeck setup        # Auto-connect Claude Code / Hermes / Antigravity"
Write-Host "  mcudeck tui          # Open interactive TUI dashboard"
Write-Host "  mcudeck sim --tcp    # Virtual board simulator"
Write-Host "Optional (for build/flash): winget install ArduinoSA.CLI"
