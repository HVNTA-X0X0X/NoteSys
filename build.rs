//! Embeds the NoteSys icon and version metadata into the Windows executable, and records how much
//! work is in this build (lines of Rust, build date) for the splash screen.
use std::path::Path;

fn count_lines(dir: &Path, files: &mut u32) -> u64 {
    let mut total = 0;
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            total += count_lines(&p, files);
        } else if p.extension().and_then(|x| x.to_str()) == Some("rs") {
            *files += 1;
            total += std::fs::read_to_string(&p).map(|s| s.lines().count() as u64).unwrap_or(0);
        }
    }
    total
}

/// Civil date (y, m, d) for days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/brand/notesys.ico");
    println!("cargo:rerun-if-changed=assets/brand/notesys.rc");
    println!("cargo:rerun-if-changed=src");
    let mut files = 0;
    let loc = count_lines(Path::new("src"), &mut files);
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, m, d) = civil((secs / 86_400) as i64);
    println!("cargo:rustc-env=NOTESYS_LOC={loc}");
    println!("cargo:rustc-env=NOTESYS_FILES={files}");
    println!("cargo:rustc-env=NOTESYS_BUILD_DATE={y:04}-{m:02}-{d:02}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let _ = embed_resource::compile("assets/brand/notesys.rc", embed_resource::NONE)
            .manifest_optional();
    }
}
