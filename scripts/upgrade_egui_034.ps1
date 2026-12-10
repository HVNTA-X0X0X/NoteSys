# NoteSys egui/eframe 0.31 -> 0.34+ + egui-wgpu Upgrade Helper (run locally on Windows with network access)
$ErrorActionPreference = "Stop"
Write-Host "1. Capturing baseline v3.8.6 tests before upgrading egui/eframe..."
cargo test --workspace --locked
Write-Host "2. Bumping egui & eframe to 0.34 in Cargo.toml..."
$toml = Get-Content Cargo.toml -Raw
$toml = $toml -replace 'eframe = \{ version = "0\.31"', 'eframe = { version = "0.34"'
$toml = $toml -replace 'egui = "0\.31"', 'egui = "0.34"'
Set-Content Cargo.toml $toml -NoNewline
Write-Host "3. Updating Cargo.lock for eframe/egui 0.34..."
cargo update -p eframe -p egui -p egui-wgpu -p egui_glow
Write-Host "4. Checking workspace compilation (review any 0.34 API migrations)..."
cargo check --workspace --all-targets
cargo test --workspace
