# Building NoteSys on Windows

Install the stable Rust MSVC toolchain, Visual Studio Build Tools with the Desktop
development with C++ workload, and Python 3. Run this from the source directory.

```powershell
.\scripts\build_v38.ps1
```

The script audits the source, runs the workspace tests, builds the desktop app, and
writes `dist/NoteSys-Setup-v0.41.0.exe` with SHA-256 checksums.

Use `-RuntimeDir <folder>` for a dynamically linked app-local OCR runtime. The folder
must contain the x64 ONNX Runtime import library `onnxruntime.lib` and the runtime
files listed in `crates/notesys-setup/src/payload.rs`.

With Inno Setup on PATH, add `-Inno` to also build the LZMA2 installer.
