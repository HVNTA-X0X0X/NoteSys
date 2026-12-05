param(
    [switch]$RunReleaseTests,
    [switch]$RunBench
)

$ErrorActionPreference = "Stop"
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)

$logDir = "dist\verification-logs"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

function Run-Step([string]$Name, [scriptblock]$Action) {
    Write-Host "`n=== $Name ===" -ForegroundColor Cyan
    & $Action 2>&1 | Tee-Object -FilePath (Join-Path $logDir "$Name.log")
    if ($LASTEXITCODE -ne 0) {
        throw "Step '$Name' failed with exit code $LASTEXITCODE"
    }
}

Run-Step "01_rustc_version" { rustc --version; cargo --version }
Run-Step "02_cargo_metadata_locked" { cargo metadata --locked --format-version 1 > $null }
Run-Step "03_cargo_fmt_check" { cargo fmt --all -- --check }
Run-Step "04_cargo_check_locked" { cargo check --workspace --all-targets --locked }
Run-Step "05_cargo_clippy_locked" { cargo clippy --workspace --all-targets --locked -- -D warnings }
Run-Step "06_cargo_test_workspace_locked" { cargo test --workspace --locked }
if ($RunReleaseTests) {
    Run-Step "07_cargo_test_release_locked" { cargo test --workspace --release --locked }
}
Run-Step "08_cargo_build_release_locked" { cargo build --workspace --release --locked }

if (Get-Command cargo-audit -ErrorAction SilentlyContinue) {
    Run-Step "09_cargo_audit" { cargo audit }
}
if (Get-Command cargo-deny -ErrorAction SilentlyContinue) {
    Run-Step "10_cargo_deny" { cargo deny check }
}
Run-Step "11_cargo_tree_duplicates" { cargo tree -d }

if ($RunBench) {
    Run-Step "12_bench_standard" { cargo run --release --locked -- --bench }
    $env:NOTESYS_LOW_POWER = "1"
    Run-Step "13_bench_low_power" { cargo run --release --locked -- --bench }
    Remove-Item Env:NOTESYS_LOW_POWER -ErrorAction SilentlyContinue
}

Write-Host "`nAll executed release gates passed. Logs written to $logDir" -ForegroundColor Green
