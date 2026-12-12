# Building & Running NoteSys v0.6.0 on Windows 11

## Requirements

- **OS:** Windows 11 (x64, Per-Monitor High-DPI aware)
- **GPU:** Any DirectX 12 or Vulkan capable GPU (pure `wgpu`; legacy OpenGL/`glow` has been removed)
- **Toolchain:** Rust `1.92+` (`x86_64-pc-windows-msvc`), Visual Studio 2022 C++ Build Tools, Python `3.11+`

## Quick Start

```powershell
# Full audit, lockfile check, workspace tests, release build, and native installer
.\scripts\build_v38.ps1

# Optional: bundle ONNX Runtime + DirectML DLLs for hardware-accelerated local OCR
.\scripts\build_v38.ps1 -RuntimeDir "C:\path\to\onnxruntime-win-x64"

# Optional: also build Inno Setup installer
.\scripts\build_v38.ps1 -Inno
```

## Updating Toolchains & Dependencies

Run the unified dependency & third-party updater (uses `winget`, `pip`, `npm`, and `cargo` with automatic rollback on failure):

```powershell
.\scripts\update_deps.ps1
```

Skip individual package managers if desired (`-SkipWinget`, `-SkipPip`, `-SkipNpm`, or `-OfflineOnly`).

## Diagnostics & Logging

NoteSys uses a leveled logger (`src/logging.rs`) controlled via environment variables:

```powershell
$env:NOTESYS_LOG = "info"           # off | error | warn | info | debug
$env:NOTESYS_TRACE_STARTUP = "1"    # log WGPU adapter & startup frame timings
.\target\release\notesys.exe
```
