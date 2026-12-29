//! Advisory lock that keeps two directory-mode instances off the same tree.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use anyhow::Context;
use fs2::FileExt;

/// Exclusive lock on a directory root, released on drop.
pub struct DirLock {
    file: File,
}

impl DirLock {
    /// Lock `dir`, failing if another instance already holds it.
    pub fn acquire(dir: &Path) -> anyhow::Result<Self> {
        let path = lock_path_for(dir);
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("failed to open lock file {}", path.display()))?;
        if let Err(error) = FileExt::try_lock_exclusive(&file) {
            if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
                anyhow::bail!("another mdt instance is already running on {}", dir.display());
            }
            return Err(error).with_context(|| format!("failed to lock {}", path.display()));
        }
        // Keep the file linked so all contenders lock the same inode.
        Ok(Self { file })
    }
}

impl Drop for DirLock {
    fn drop(&mut self) {
        // Release immediately even if a child briefly inherited the descriptor before exec.
        let _ = FileExt::unlock(&self.file);
    }
}

/// Location of the advisory lock file for a given canonical root directory.
///
/// Locks are kept under `$XDG_RUNTIME_DIR/mdt/` (falling back to the system temp
/// directory), named by a hash of the root path, so mdt never writes into the
/// directory it is viewing.
pub(crate) fn lock_path_for(root: &Path) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("mdt");
    // Best effort: if this fails, opening the lock file reports the real error.
    let _ = std::fs::create_dir_all(&dir);

    // FNV-1a: stable across builds so different mdt versions agree on the path.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    dir.join(format!("{hash:016x}.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempTestDir;

    #[test]
    fn second_acquire_fails_and_keeps_the_file() {
        let dir = TempTestDir::new("mdt-test-lock-second");
        let _held = DirLock::acquire(dir.path()).unwrap();

        let err = DirLock::acquire(dir.path()).err().unwrap();

        assert!(err.to_string().contains("another mdt instance is already running on"));
        assert!(lock_path_for(dir.path()).exists());
    }

    #[test]
    fn delayed_contender_cannot_lock_a_different_file_after_drop() {
        let dir = TempTestDir::new("mdt-test-lock-drop");
        let lock = DirLock::acquire(dir.path()).unwrap();
        let delayed = OpenOptions::new().write(true).open(lock_path_for(dir.path())).unwrap();

        drop(lock);
        let successor = DirLock::acquire(dir.path()).unwrap();

        assert!(FileExt::try_lock_exclusive(&delayed).is_err());
        drop(successor);
        assert!(FileExt::try_lock_exclusive(&delayed).is_ok());
    }

    #[test]
    fn reacquire_after_drop_succeeds() {
        let dir = TempTestDir::new("mdt-test-lock-reacquire");
        drop(DirLock::acquire(dir.path()).unwrap());

        assert!(DirLock::acquire(dir.path()).is_ok());
    }

    #[test]
    fn lock_path_is_outside_the_viewed_tree() {
        let root = Path::new("/some/project/docs");
        let lock = lock_path_for(root);
        assert!(!lock.starts_with(root), "lock must not be written inside the root: {lock:?}");
        assert_eq!(lock.extension().and_then(|e| e.to_str()), Some("lock"));
        assert_eq!(lock.parent().and_then(Path::file_name).and_then(|n| n.to_str()), Some("mdt"));
    }

    #[test]
    fn lock_path_is_stable_per_root_and_distinct_across_roots() {
        let a = Path::new("/some/project/docs");
        let b = Path::new("/some/project/notes");
        assert_eq!(lock_path_for(a), lock_path_for(a));
        assert_ne!(lock_path_for(a), lock_path_for(b));
    }
}
