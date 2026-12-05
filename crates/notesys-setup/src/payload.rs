//! The compressed NoteSys program rides on the end of Setup: `[payload][u64 LE length][MAGIC]`.
//! Appending it after linking (see `notesys-pack`) lets `Uninstall.exe` be a copy of Setup
//! without the payload, a few MB instead of the whole installer.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const APP_EXE: &str = "NoteSys.exe";
pub const RUNTIME_FILES: &[&str] = &[
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
    "DirectML.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "ONNX-Runtime-LICENSE.txt",
    "ONNX-Runtime-ThirdPartyNotices.txt",
    "DirectML-LICENSE.txt",
    "DirectML-LICENSE-CODE.txt",
    "DirectML-ThirdPartyNotices.txt",
];

pub const MAGIC: &[u8; 8] = b"NSPAYLD1";
const TRAILER: u64 = 16;

/// `stub` followed by `payload` and its trailer.
#[allow(dead_code)]
pub fn append(stub: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(stub.len() + payload.len() + TRAILER as usize);
    out.extend_from_slice(stub);
    out.extend_from_slice(payload);
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(MAGIC);
    out
}

/// Where the payload starts and how long it is, if the file has one.
fn locate(f: &mut File) -> io::Result<Option<(u64, u64)>> {
    let total = f.seek(SeekFrom::End(0))?;
    if total < TRAILER {
        return Ok(None);
    }
    f.seek(SeekFrom::Start(total - TRAILER))?;
    let mut t = [0u8; 16];
    f.read_exact(&mut t)?;
    if &t[8..] != MAGIC {
        return Ok(None);
    }
    let len = u64::from_le_bytes(t[..8].try_into().map_err(std::io::Error::other)?);
    if len == 0 || len > total - TRAILER {
        return Ok(None);
    }
    Ok(Some((total - TRAILER - len, len)))
}

/// The payload carried by the program file at `path`.
pub fn read_payload(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut f = File::open(path)?;
    let Some((start, len)) = locate(&mut f)? else { return Ok(None) };
    f.seek(SeekFrom::Start(start))?;
    let mut buf = vec![0u8; len as usize];
    f.read_exact(&mut buf)?;
    Ok(Some(buf))
}

/// Copy the program file without its payload: the uninstaller.
pub fn copy_without_payload(src: &Path, dst: &Path) -> io::Result<()> {
    let mut f = File::open(src)?;
    let keep = match locate(&mut f)? {
        Some((start, _)) => start,
        None => f.seek(SeekFrom::End(0))?,
    };
    f.seek(SeekFrom::Start(0))?;
    let mut out = File::create(dst)?;
    io::copy(&mut f.take(keep), &mut out)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_is_found_again_and_stripped() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("setup.exe");
        std::fs::write(&exe, append(b"MZ-the-program", b"compressed-notesys")).unwrap();
        assert_eq!(read_payload(&exe).unwrap().as_deref(), Some(&b"compressed-notesys"[..]));
        let un = tmp.path().join("Uninstall.exe");
        copy_without_payload(&exe, &un).unwrap();
        assert_eq!(std::fs::read(&un).unwrap(), b"MZ-the-program");
        assert_eq!(read_payload(&un).unwrap(), None, "the copy carries no payload");
    }

    #[test]
    fn a_plain_program_has_no_payload_and_copies_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("plain.exe");
        std::fs::write(&exe, b"just a program").unwrap();
        assert_eq!(read_payload(&exe).unwrap(), None);
        let copy = tmp.path().join("copy.exe");
        copy_without_payload(&exe, &copy).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), b"just a program");
        let tiny = tmp.path().join("tiny");
        std::fs::write(&tiny, b"x").unwrap();
        assert_eq!(read_payload(&tiny).unwrap(), None);
    }

    #[test]
    fn a_lying_length_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("bad.exe");
        let mut bytes = b"short".to_vec();
        bytes.extend_from_slice(&u64::MAX.to_le_bytes());
        bytes.extend_from_slice(MAGIC);
        std::fs::write(&exe, bytes).unwrap();
        assert_eq!(read_payload(&exe).unwrap(), None);
    }
}
