//! Shared file-import, magic-byte, and archive-extraction safety helpers.
//!
//! Protects NoteSys against Zip Slip path traversal, Windows reserved device names,
//! decompression bombs (spoofed ZIP/gzip headers), and extension-spoofed imports.

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Hard ceiling for a single imported file (512 MiB).
pub const MAX_IMPORT_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Hard ceiling for a single decompressed archive entry (256 MiB).
#[allow(dead_code)]
pub const MAX_ARCHIVE_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportKind {
    ZipArchive,
    Pdf,
    Png,
    Jpeg,
    Tiff,
    Bmp,
    Gif,
    Webp,
    Gzip,
    Wav,
    Svg,
    Ole2Doc,
}

fn is_windows_reserved_stem(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or(component);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Sanitize an archive entry path to prevent Zip Slip, absolute/UNC writes, and Windows device-name hazards.
pub fn sanitize_archive_entry_path(raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() || raw.contains('\0') {
        return Err("Archive entry path is empty or contains NUL byte".into());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || normalized.starts_with("//") {
        return Err(format!("Rejected absolute/UNC archive path: {raw}"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Rejected drive-qualified archive path: {raw}"));
    }
    let mut out = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("Rejected path traversal in archive entry: {raw}"));
        }
        if is_windows_reserved_stem(seg) {
            return Err(format!("Rejected Windows reserved name in archive entry: {raw}"));
        }
        for c in Path::new(seg).components() {
            match c {
                Component::Normal(p) => out.push(p),
                _ => return Err(format!("Rejected unsafe path component in archive entry: {raw}")),
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(format!("Archive entry resolved to empty path: {raw}"));
    }
    Ok(out)
}

/// Read up to `max_bytes` from `reader` without trusting reported archive sizes (anti-zip-bomb).
pub fn read_bounded<R: Read>(reader: R, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("{label}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("{label}: decompressed data exceeds {} MiB safety limit", max_bytes / (1024 * 1024)));
    }
    Ok(buf)
}

/// Verify magic bytes / file signature so renamed or disguised files are rejected before parsing.
pub fn validate_magic_bytes(bytes: &[u8], kind: ImportKind) -> Result<(), String> {
    let ok = match kind {
        ImportKind::ZipArchive => {
            bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") || bytes.starts_with(b"PK\x07\x08")
        }
        ImportKind::Pdf => {
            // Allow up to 1024 leading bytes per PDF spec, but require %PDF- header.
            let head = &bytes[..bytes.len().min(1024)];
            head.windows(5).any(|w| w == b"%PDF-")
        }
        ImportKind::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        ImportKind::Jpeg => bytes.starts_with(b"\xFF\xD8\xFF"),
        ImportKind::Tiff => bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*"),
        ImportKind::Bmp => bytes.starts_with(b"BM"),
        ImportKind::Gif => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        ImportKind::Webp => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        ImportKind::Gzip => bytes.starts_with(&[0x1F, 0x8B]),
        ImportKind::Wav => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        ImportKind::Ole2Doc => bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]),
        ImportKind::Svg => {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
            let has_svg = head.contains("<svg");
            let full = String::from_utf8_lossy(bytes).to_ascii_lowercase();
            let dangerous = full.contains("<script") || full.contains("javascript:") || full.contains("onload=") || full.contains("onerror=");
            has_svg && !dangerous
        }
    };
    if ok {
        Ok(())
    } else {
        Err(format!("File signature does not match expected {kind:?} format"))
    }
}

/// Validate a file on disk against both `max_bytes` and its expected magic-byte signature.
pub fn validate_import_file(path: &Path, kind: ImportKind, max_bytes: u64) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "File {} ({:.1} MiB) exceeds {} MiB limit",
            path.display(),
            meta.len() as f64 / (1024.0 * 1024.0),
            max_bytes / (1024 * 1024)
        ));
    }
    let mut f = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let probe_len = if kind == ImportKind::Svg { 256 * 1024 } else { 4096 };
    let mut buf = Vec::with_capacity(probe_len.min(meta.len() as usize));
    f.by_ref().take(probe_len as u64).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    validate_magic_bytes(&buf, kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_path_sanitizer_rejects_traversal_and_reserved_names() {
        assert!(sanitize_archive_entry_path("../evil.txt").is_err());
        assert!(sanitize_archive_entry_path("a/../../evil.txt").is_err());
        assert!(sanitize_archive_entry_path("/etc/passwd").is_err());
        assert!(sanitize_archive_entry_path(r"\\server\share\x").is_err());
        assert!(sanitize_archive_entry_path(r"C:\Windows\win.ini").is_err());
        assert!(sanitize_archive_entry_path("CON.txt").is_err());
        assert!(sanitize_archive_entry_path("sub/NUL").is_err());
        assert!(sanitize_archive_entry_path("bad\0name").is_err());
        assert_eq!(sanitize_archive_entry_path("assets/img_1.png").unwrap(), PathBuf::from("assets").join("img_1.png"));
    }

    #[test]
    fn bounded_reader_blocks_decompression_bombs() {
        let data = vec![0x41u8; 1024];
        assert_eq!(read_bounded(data.as_slice(), 1024, "test").unwrap().len(), 1024);
        assert!(read_bounded(data.as_slice(), 1023, "test").is_err());
    }

    #[test]
    fn magic_byte_validator_checks_signatures_and_svg_scripts() {
        assert!(validate_magic_bytes(b"PK\x03\x04rest", ImportKind::ZipArchive).is_ok());
        assert!(validate_magic_bytes(b"NOTAZIP", ImportKind::ZipArchive).is_err());
        assert!(validate_magic_bytes(b"%PDF-1.7\n", ImportKind::Pdf).is_ok());
        assert!(validate_magic_bytes(b"MZ\x90\x00", ImportKind::Pdf).is_err());
        assert!(validate_magic_bytes(b"\x89PNG\r\n\x1a\n", ImportKind::Png).is_ok());
        assert!(validate_magic_bytes(b"<svg viewBox='0 0 10 10'></svg>", ImportKind::Svg).is_ok());
        assert!(validate_magic_bytes(b"<svg><script>alert(1)</script></svg>", ImportKind::Svg).is_err());
    }
}
