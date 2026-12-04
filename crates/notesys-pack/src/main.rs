//! `notesys-pack <setup-stub.exe> <NoteSys.exe> <out.exe>`: compress the program and append it to
//! the installer, producing the finished `NoteSys-Setup.exe`. Runs on the build machine.

#[path = "../../notesys-setup/src/payload.rs"]
#[allow(dead_code)]
mod payload;

use std::io::{Cursor, Write};
use std::path::Path;

fn build_bundle(app: &[u8], runtime_dir: &Path) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    archive.start_file(payload::APP_EXE, options).map_err(|e| e.to_string())?;
    archive.write_all(app).map_err(|e| e.to_string())?;
    for name in payload::RUNTIME_FILES {
        let path = runtime_dir.join(name);
        let mut file = std::fs::File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        archive.start_file(*name, options).map_err(|e| e.to_string())?;
        std::io::copy(&mut file, &mut archive).map_err(|e| e.to_string())?;
    }
    Ok(archive.finish().map_err(|e| e.to_string())?.into_inner())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !(3..=4).contains(&args.len()) {
        eprintln!("usage: notesys-pack <setup-stub.exe> <NoteSys.exe> <out.exe> [runtime-dir]");
        std::process::exit(2);
    }
    let result = (|| -> Result<(usize, usize, usize), String> {
        let stub = std::fs::read(&args[0]).map_err(|e| format!("{}: {e}", args[0]))?;
        let app = std::fs::read(&args[1]).map_err(|e| format!("{}: {e}", args[1]))?;
        let packed = if let Some(runtime_dir) = args.get(3) {
            build_bundle(&app, Path::new(runtime_dir))?
        } else {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            gz.write_all(&app).map_err(|e| e.to_string())?;
            gz.finish().map_err(|e| e.to_string())?
        };
        let out = payload::append(&stub, &packed);
        std::fs::write(&args[2], &out).map_err(|e| format!("{}: {e}", args[2]))?;
        Ok((stub.len(), packed.len(), out.len()))
    })();
    match result {
        Ok((stub, packed, total)) => println!("setup {stub} B + compressed program {packed} B = {total} B -> {}", args[2]),
        Err(e) => {
            eprintln!("pack failed: {e}");
            std::process::exit(1);
        }
    }
}
