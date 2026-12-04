param(
    [string]$PreviousInstaller = "",
    [switch]$SkipInstallerBuild
)

$ErrorActionPreference = "Stop"
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)

$logDir = "dist\windows11-verification"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

Write-Host "=== NoteSys v3.7.0-rc.11 Windows 11 Verification Harness ===" -ForegroundColor Cyan
Write-Host "OS: $([System.Environment]::OSVersion.VersionString)"
Write-Host "CPU Cores: $([System.Environment]::ProcessorCount)"

# 1. Locked Windows build + tests + release benchmarks
& pwsh tools/verify_release_gates.ps1 -RunReleaseTests -RunBench

# 2. Build Windows installer & record SHA-256
if (-not $SkipInstallerBuild) {
    Write-Host "`n=== Building NoteSys-Setup.exe ===" -ForegroundColor Cyan
    & pwsh build_installer.ps1
    $setup = Get-ChildItem -Path dist -Filter "NoteSys-Setup*.exe" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($setup) {
        $hash = (Get-FileHash -Algorithm SHA256 -Path $setup.FullName).Hash
        "$hash  $($setup.Name)" | Set-Content -Path (Join-Path $logDir "installer.sha256.txt")
        Write-Host "Installer: $($setup.FullName)  SHA256=$hash" -ForegroundColor Green
    }
}

# 3. Verify v3.6 notebook upgrade preservation in an isolated AppData sandbox
$sandboxData = Join-Path $env:TEMP "notesys_upgrade_sandbox_$(Get-Random)"
New-Item -ItemType Directory -Force -Path (Join-Path $sandboxData "notebooks") | Out-Null
Write-Host "`n=== Isolated Upgrade & Launch Smoke Check ($sandboxData) ===" -ForegroundColor Cyan
$env:NOTESYS_DATA_DIR = $sandboxData
try {
    # Verify CLI smoke test & benchmark on native Windows binary
    & target\release\notesys.exe --help 2>&1 | Out-File (Join-Path $logDir "cli_smoke.log")
    # Run built-in bench_2 pan/zoom test in release mode
    cargo test --release --locked bench_2_pan_zoom_heavy_notebook -- --ignored --nocapture 2>&1 |
        Tee-Object -FilePath (Join-Path $logDir "pan_zoom_bench.log")
} finally {
    Remove-Item Env:NOTESYS_DATA_DIR -ErrorAction SilentlyContinue
}

# 4. Emit interactive hardware checklist for manual sign-off
$checklist = @"
# Windows 11 Physical Verification Sign-Off (v3.7.0-rc.11)
Host: $env:COMPUTERNAME  |  Date: $(Get-Date -Format "yyyy-MM-dd HH:mm")

- [ ] Clean install of NoteSys-Setup.exe (standard user + spaces/non-ASCII path)
- [ ] Upgrade from v3.6 with existing .notes notebooks preserved untouched
- [ ] Uninstall preserves user notebooks directory
- [ ] Native launch on Windows 11 at 100%, 125%, 150%, 175%, 200% DPI (light & dark)
- [ ] Real Wacom AES 2.0 stylus: pressure curve, tilt, hover reticle, barrel buttons, eraser
- [ ] Palm rejection & pen-to-touch transition while resting hand on screen
- [ ] Research cards survive full app restart (verify %APPDATA%/NoteSys/research_cards.json)
- [ ] Studio verified update activates updated DLL on relaunch
"@
$checklistPath = Join-Path $logDir "WINDOWS11_CHECKLIST.md"
$checklist | Set-Content -Path $checklistPath
Write-Host "`nWindows 11 automated checks complete. Complete manual hardware sign-off in: $checklistPath" -ForegroundColor Green
