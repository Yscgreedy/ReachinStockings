//! Same-directory staging for the session CLI and exclusive test workspaces.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

pub fn claim<T>(
    parent: &Path,
    label: &str,
    sequence: &AtomicUsize,
    create: impl Fn(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    loop {
        let n = sequence.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(
            ".body-session-{label}-{}-{n}.tmp",
            std::process::id()
        ));
        match create(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
            Ok(item) => return Ok((path, item)),
        }
    }
}

// Only remove the name we created. Never retry an existing final destination.
pub fn publish(path: &Path, bytes: &[u8], sequence: &AtomicUsize) -> Result<(), String> {
    let parent = path.parent().ok_or("expected an output file name")?;
    let (tmp, mut file) = claim(parent, "save", sequence, |candidate| {
        if candidate == path {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::File::create_new(candidate)
    })
    .map_err(|e| format!("stage session: {e}"))?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| fs::hard_link(&tmp, path));
    if let Err(e) = fs::remove_file(&tmp) {
        eprintln!("clean up {}: {e}", tmp.display());
    }
    result.map_err(|e| format!("publish new session {}: {e}", path.display()))
}
