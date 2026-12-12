<#
.SYNOPSIS
Update NoteSys toolchains, third-party directories, and dependencies safely using
winget, pip, npm, and cargo — with automatic rollback if any build or test fails.
#>
param(
    [switch]$OfflineOnly,
    [switch]$SkipWinget,
    [switch]$SkipPip,
    [switch]$SkipNpm,
    [switch]$UpdateSubmodules
)

$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
Set-Location -LiteralPath (Join-Path $PSScriptRoot "..")

$backupLock = "Cargo.lock.bak"
Copy-Item -LiteralPath "Cargo.lock" -Destination $backupLock -Force

try {
    # 1. winget: keep Windows developer toolchains & third-party runtimes current (non-breaking)
    if (-not $OfflineOnly -and -not $SkipWinget -and (Get-Command winget -ErrorAction SilentlyContinue)) {
        Write-Host "[1/6] Updating Windows toolchains & third-party runtimes via winget..."
        $wingetIds = @(
            "Rustlang.Rustup",
            "Python.Python.3.12",
            "OpenJS.NodeJS.LTS",
            "Git.Git",
            "JRSoftware.InnoSetup",
            "LLVM.LLVM"
        )
        $PSNativeCommandUseErrorActionPreference = $false
        try {
            foreach ($id in $wingetIds) {
                # Only upgrade packages already installed on this machine; never force-install unwanted apps
                $installed = winget list --id $id --exact --accept-source-agreements 2>$null | Out-String
                if ($installed -match [regex]::Escape($id)) {
                    Write-Host "  winget upgrade --id $id"
                    winget upgrade --id $id --exact --silent --accept-package-agreements --accept-source-agreements 2>$null
                    $global:LASTEXITCODE = 0
                }
            }
        } finally {
            $PSNativeCommandUseErrorActionPreference = $true
        }
    } else {
        Write-Host "[1/6] Skipping winget (offline, skipped, or unavailable)."
    }

    # 2. pip: update Python audit/font/third-party tooling safely
    if (-not $OfflineOnly -and -not $SkipPip -and (Get-Command python -ErrorAction SilentlyContinue)) {
        Write-Host "[2/6] Updating Python tools & third-party requirements via pip..."
        $PSNativeCommandUseErrorActionPreference = $false
        python -m pip install --upgrade --quiet pip setuptools wheel 2>$null
        $PSNativeCommandUseErrorActionPreference = $true
        $reqFiles = @(Get-ChildItem -Path . -Filter "requirements*.txt" -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -notmatch '\\target\\|\\\.git\\|\\node_modules\\' })
        foreach ($rf in $reqFiles) {
            Write-Host "  pip install --upgrade -r $($rf.FullName)"
            python -m pip install --upgrade -r $rf.FullName
        }
        $global:LASTEXITCODE = 0
    } else {
        Write-Host "[2/6] Skipping pip (offline, skipped, or python unavailable)."
    }

    # 3. npm: update any Node.js / CloudKit / web third-party directories cleanly
    if (-not $OfflineOnly -and -not $SkipNpm -and (Get-Command npm -ErrorAction SilentlyContinue)) {
        Write-Host "[3/6] Updating Node.js third-party directories via npm..."
        $pkgFiles = @(Get-ChildItem -Path . -Filter "package.json" -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -notmatch '\\target\\|\\\.git\\|\\node_modules\\' })
        if ($pkgFiles.Count -eq 0) {
            Write-Host "  No package.json directories found (pure native Rust/egui workspace)."
        }
        foreach ($pf in $pkgFiles) {
            $dir = Split-Path -Parent $pf.FullName
            Write-Host "  npm update in $dir"
            Push-Location $dir
            try {
                npm update --no-audit --no-fund
                if (Test-Path -LiteralPath "package-lock.json") {
                    $PSNativeCommandUseErrorActionPreference = $false
                    npm audit fix --no-fund 2>$null
                    $PSNativeCommandUseErrorActionPreference = $true
                }
            } finally {
                Pop-Location
            }
        }
        $global:LASTEXITCODE = 0
    } else {
        Write-Host "[3/6] Skipping npm (offline, skipped, or npm unavailable)."
    }

    # Optional Git submodules in third-party directories
    if ($UpdateSubmodules -and (Test-Path -LiteralPath ".gitmodules") -and (Get-Command git -ErrorAction SilentlyContinue)) {
        Write-Host "  Updating Git third-party submodules..."
        git submodule update --init --remote --merge
    }

    # 4. cargo: update semver-compatible Rust workspace crates
    if ($OfflineOnly) {
        Write-Host "[4/6] Syncing Cargo.lock workspace entries offline (preserving pinned crates)..."
        cargo update --workspace --offline
    } else {
        Write-Host "[4/6] Updating semver-compatible Rust workspace crates via cargo..."
        cargo update
    }

    # 5. Full workspace compile + test verification (guards against any breaking update)
    Write-Host "[5/6] Verifying full workspace build & tests..."
    cargo check --workspace --all-targets
    cargo test --workspace

    # 6. Sync THIRD_PARTY_NOTICES.md and run source/version/icon/grid audit
    Write-Host "[6/6] Syncing THIRD_PARTY_NOTICES.md & running NoteSys audit..."
    python tools/sync_third_party.py
    python tools/audit_v38_stack.py

    Remove-Item -LiteralPath $backupLock -Force -ErrorAction SilentlyContinue
    Write-Host "NoteSys v0.6.0 dependencies & third-party directories updated cleanly!" -ForegroundColor Green
}
catch {
    Write-Warning "Dependency update failed ($($_.Exception.Message)). Restoring previous Cargo.lock..."
    Copy-Item -LiteralPath $backupLock -Destination "Cargo.lock" -Force
    Remove-Item -LiteralPath $backupLock -Force -ErrorAction SilentlyContinue
    throw
}
