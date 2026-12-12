param(
    [string]$RuntimeDir,
    [switch]$Inno
)

$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
Set-Location -LiteralPath (Join-Path $PSScriptRoot "..")

$cargoToml = Get-Content -LiteralPath "Cargo.toml" -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not read package.version from Cargo.toml."
}
$Version = $Matches[1]
Write-Host "Building NoteSys v$Version..."

if ($RuntimeDir) {
    $RuntimeDir = (Resolve-Path -LiteralPath $RuntimeDir).Path
    if (!(Test-Path -LiteralPath (Join-Path $RuntimeDir "onnxruntime.lib"))) {
        throw "RuntimeDir must contain the x64 ONNX Runtime import library."
    }
    $env:ORT_LIB_LOCATION = $RuntimeDir
    $env:ORT_PREFER_DYNAMIC_LINK = "1"
    $env:Path = "$RuntimeDir;$env:Path"
}

python tools/audit_v38_stack.py
if ($LASTEXITCODE -ne 0) { throw "NoteSys source audit failed." }

# Sync Cargo.lock cleanly offline if Cargo.toml features/versions changed (e.g. glow removal -> v0.6.0)
$PSNativeCommandUseErrorActionPreference = $false
cargo metadata --locked --format-version 1 2>$null | Out-Null
$lockMismatch = $LASTEXITCODE
if ($lockMismatch -ne 0) {
    Write-Host "Syncing Cargo.lock workspace entries & pruned features (preserving pinned crates)..."
    cargo update --workspace --offline 2>$null
    if ($LASTEXITCODE -ne 0) {
        $PSNativeCommandUseErrorActionPreference = $true
        cargo update --workspace
    }
}
$PSNativeCommandUseErrorActionPreference = $true

cargo check --workspace --all-targets --locked
if ($LASTEXITCODE -ne 0) { throw "Workspace check failed." }
cargo test --workspace --locked
if ($LASTEXITCODE -ne 0) { throw "Workspace tests failed." }
cargo build --release --workspace --locked
if ($LASTEXITCODE -ne 0) { throw "Release build failed." }

New-Item -ItemType Directory -Force -Path "dist" | Out-Null
Copy-Item "target\release\notesys.exe" "dist\NoteSys.exe" -Force
$setup = "dist\NoteSys-Setup-v$Version.exe"
$packArgs = @("target\release\NoteSys-Setup.exe", "dist\NoteSys.exe", $setup)
if ($RuntimeDir) { $packArgs += $RuntimeDir }
& "target\release\notesys-pack.exe" @packArgs
if ($LASTEXITCODE -ne 0) { throw "Setup packaging failed." }
if (!(Test-Path -LiteralPath $setup) -or ((Get-Item -LiteralPath $setup).Length -le 0)) {
    throw "Expected packaged installer missing or empty: $setup"
}
$hashed = @("dist\NoteSys.exe", $setup)

if ($Inno) {
    $innoArgs = @("/DAppVersion=$Version", "installer\NoteSys.iss")
    if ($RuntimeDir) { $innoArgs += "/DRuntimeDir=$RuntimeDir" }
    & iscc @innoArgs
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup compilation failed." }
    $innoSetup = "dist\NoteSys-Setup-v$Version-Inno.exe"
    if (!(Test-Path -LiteralPath $innoSetup)) {
        throw "Expected Inno installer missing: $innoSetup"
    }
    $hashed += $innoSetup
}

Get-FileHash -Algorithm SHA256 -LiteralPath $hashed |
    ForEach-Object { "{0}  {1}" -f $_.Hash.ToLowerInvariant(), (Split-Path -Leaf $_.Path) } |
    Set-Content -LiteralPath "dist\SHA256SUMS.txt" -Encoding ascii

if (!(Test-Path -LiteralPath "dist\SHA256SUMS.txt")) {
    throw "Expected dist\SHA256SUMS.txt missing."
}
Write-Host "Packaged NoteSys v$Version successfully: $($hashed -join ', ')"
