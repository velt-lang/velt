//! The contents of a package as far as they can be compiled into a program, for
//! [`with_std`](crate::with_std): each file's name and checksum, and one of all of them. Compiled into
//! veltc's build script too (`build.rs`), which has the tested package's own: it uses nothing of this
//! crate.

use std::path::Path;

use sha2::{Digest, Sha256};

/// A file's path below the package (`/`-separated), and the SHA-256 of its bytes.
pub type File = (String, [u8; 32]);

/// The manifest, all of `src`, and what a package with C code has besides. A README and tests aren't
/// among them: no module of the package imports one, and a velt's download has its copy without.
const PARTS: &[&str] = &[
    "package.velt",
    "src",
    "native",
    "c-headers.json",
    "native-libraries.json",
];

/// The files of the package at `root`, sorted, as they are now. `None` when one can't be read, or for a
/// link or whatever else is no file: what it leads to may be anything.
pub fn of(root: &Path) -> Option<Vec<File>> {
    let mut out = vec![];
    for part in PARTS {
        let path = root.join(part);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => add(&path, part.to_string(), &mut out)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    out.sort();
    Some(out)
}

fn add(path: &Path, name: String, out: &mut Vec<File>) -> Option<()> {
    let kind = std::fs::symlink_metadata(path).ok()?.file_type();
    if kind.is_file() {
        out.push((name, sum(&std::fs::read(path).ok()?)));
    } else if kind.is_dir() {
        for entry in std::fs::read_dir(path).ok()? {
            let entry = entry.ok()?;
            let below = format!("{name}/{}", entry.file_name().to_str()?);
            add(&entry.path(), below, out)?;
        }
    } else {
        return None;
    }
    Some(())
}

/// The checksum of a file with the contents `bytes`.
pub fn sum(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// One checksum of all `files`, their names among it.
pub fn of_all(files: &[File]) -> String {
    let mut all = Sha256::new();
    for (name, sum) in files {
        all.update((name.len() as u64).to_le_bytes());
        all.update(name.as_bytes());
        all.update(sum);
    }
    (all.finalize().iter())
        .map(|b| format!("{b:02x}"))
        .collect()
}
