//! Safe file writes: never through a link someone left in the way.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Replace `path` with `contents` atomically. The temp file gets a fresh,
/// unpredictable name and is created with O_EXCL (which never follows a link),
/// and rename() replaces a link at `path` itself rather than writing through it.
pub fn atomic_write(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let dir = path.parent().ok_or_else(|| io::Error::other("no parent directory"))?;
    let name = path.file_name().ok_or_else(|| io::Error::other("no file name"))?.to_string_lossy();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);

    for _ in 0..8 {
        let tmp = dir.join(format!(
            ".{name}.{}.{}.{:08x}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed),
            nanos ^ rand_u32()
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp);
        let mut file = match file {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = file.write_all(contents).and_then(|_| file.sync_data()).and_then(|_| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    Err(io::Error::other("cannot create a temporary file"))
}

fn rand_u32() -> u32 {
    let mut b = [0u8; 4];
    // getrandom(2) never blocks for 4 bytes once the system is up.
    let n = unsafe { libc::getrandom(b.as_mut_ptr().cast(), b.len(), libc::GRND_NONBLOCK) };
    if n == 4 { u32::from_ne_bytes(b) } else { 0 }
}

/// A directory only this user can use: created 0700, and refused if it is a
/// link or belongs to someone else.
pub fn private_dir(path: PathBuf) -> io::Result<PathBuf> {
    match DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(&path)?;
    if !meta.file_type().is_dir() || meta.uid() != unsafe { libc::getuid() } || meta.mode() & 0o022 != 0 {
        return Err(io::Error::other(format!("{} is not a private directory of yours", path.display())));
    }
    Ok(path)
}
