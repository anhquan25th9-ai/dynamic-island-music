$ErrorActionPreference = "Stop"

Write-Host "=== Dynamic Island Music — Standalone Windows Build ===" -ForegroundColor Cyan

$env:Path += ";$env:USERPROFILE\.cargo\bin"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Rust (cargo/rustc) is not installed." -ForegroundColor Yellow
    Write-Host "Install Rust + Visual Studio C++ Build Tools with:" -ForegroundColor Yellow
    Write-Host "  winget install --id Rustlang.Rustup -e" -ForegroundColor White
    Write-Host "  winget install --id Microsoft.VisualStudio.2022.BuildTools --override `"--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended`"" -ForegroundColor White
    exit 1
}

Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    Write-Host "1/3 Running Rust unit tests (Track Matcher & IPC)..." -ForegroundColor Green
    Push-Location src-tauri
    cargo test
    Pop-Location

    Write-Host "2/3 Building frontend bundle (TypeScript + Vite)..." -ForegroundColor Green
    npm.cmd run build

    Write-Host "3/3 Building standalone Windows executable (.exe + .msi + NSIS)..." -ForegroundColor Green
    npm.cmd run tauri build

    Write-Host "`nBuild succeeded! Artifacts:" -ForegroundColor Cyan
    Write-Host "  Portable EXE : src-tauri\target\release\dynamic-island-music.exe"
    Write-Host "  NSIS Setup   : src-tauri\target\release\bundle\nsis\"
    Write-Host "  MSI Setup    : src-tauri\target\release\bundle\msi\"
}
finally {
    Pop-Location
}
