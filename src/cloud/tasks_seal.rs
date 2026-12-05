//! Seals `tasks.bin` with the same protector as the credential vault (Windows: DPAPI, so only this
//! Windows user on this computer can read it; elsewhere ChaCha20-Poly1305 with a key file).

use std::path::Path;

use super::vault::default_protector;
use crate::model::tasks::{Sealer, set_sealer};

struct VaultSealer;

impl Sealer for VaultSealer {
    fn id(&self) -> u8 {
        default_protector(Path::new(".")).id()
    }
    fn protect(&self, dir: &Path, plain: &[u8]) -> Result<Vec<u8>, String> {
        default_protector(dir).protect(plain).map_err(|e| e.to_string())
    }
    fn unprotect(&self, dir: &Path, sealed: &[u8]) -> Result<Vec<u8>, String> {
        default_protector(dir).unprotect(sealed).map_err(|e| e.to_string())
    }
}

/// Register the sealer; call before the task list is first loaded. Safe to call again.
pub fn install() {
    set_sealer(Box::new(VaultSealer));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tasks::{SavedTaskItem, TaskStore};

    #[test]
    fn the_saved_file_is_sealed_and_a_damaged_one_reads_as_empty() {
        install();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("tasks.bin");
        let mut store = TaskStore::default();
        store.merge_confirmed(vec![SavedTaskItem { title: "Submit lab report".into(), ..Default::default() }]);
        store.save_to(&p).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert_eq!(&raw[..4], b"NST1");
        assert!(!String::from_utf8_lossy(&raw).contains("lab report"), "the file must not contain the task text");
        assert_eq!(TaskStore::load_from(&p).items.len(), 1);
        let mut bad = raw.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xff;
        std::fs::write(&p, &bad).unwrap();
        assert!(TaskStore::load_from(&p).items.is_empty());
    }

    #[test]
    fn an_old_plain_file_is_sealed_once_and_removed() {
        install();
        let dir = tempfile::tempdir().unwrap();
        let (sealed, legacy) = (dir.path().join("tasks.bin"), dir.path().join("tasks.json"));
        std::fs::write(&legacy, br#"{"items":[{"title":"Pay rent"}]}"#).unwrap();
        assert_eq!(TaskStore::load_with_migration(&sealed, &legacy).items.len(), 1);
        assert!(!legacy.exists());
        assert!(!String::from_utf8_lossy(&std::fs::read(&sealed).unwrap()).contains("Pay rent"));
        assert_eq!(TaskStore::load_with_migration(&sealed, &legacy).items[0].title, "Pay rent");
    }
}
