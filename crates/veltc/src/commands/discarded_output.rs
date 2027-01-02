//! `velt build -o /dev/null` (`NUL` on Windows): the program is built, to see that it builds or
//! how long it takes, and thrown away, as `cc -o /dev/null` does. A build puts objects and stamps
//! beside the program and the linker makes its file anew, which would put files into `/dev` and,
//! for root, an ordinary file in the device's place: so it happens in a temporary directory.

use std::path::{Path, PathBuf};

use crate::cli::{BuildArgs, Emit};

/// The temporary directory of a build whose program is thrown away; removed with the value.
pub struct Discarded {
    dir: PathBuf,
}

impl Discarded {
    /// `args` building into a new temporary directory when they name the null device, else `None`.
    pub fn of(args: &BuildArgs) -> Result<Option<(Discarded, BuildArgs)>, String> {
        let writes = matches!(args.emit, Emit::Exe | Emit::Obj);
        let null = args
            .output
            .as_deref()
            .filter(|o| writes && is_null_device(o));
        let Some(null) = null else {
            return Ok(None);
        };
        let discarded = Discarded::new().map_err(|e| {
            format!(
                "cannot make a directory to build `{}` in: {e}",
                null.display()
            )
        })?;
        let args = BuildArgs {
            output: Some(discarded.dir.join("program")),
            objects_away: false,
            ..args.clone()
        };
        Ok(Some((discarded, args)))
    }

    fn new() -> std::io::Result<Discarded> {
        let base = std::env::temp_dir();
        let mut n = 0u32;
        loop {
            let dir = base.join(format!("velt-discarded-{}-{n}", std::process::id()));
            // Never one that is there already: it may be another's.
            match std::fs::create_dir(&dir) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                made => return made.map(|()| Discarded { dir }),
            }
        }
    }
}

impl Drop for Discarded {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Is `path` the null device, by its name or through a link?
#[cfg(unix)]
fn is_null_device(path: &Path) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let device = |p: &Path| {
        let meta = std::fs::metadata(p).ok()?;
        meta.file_type().is_char_device().then(|| meta.rdev())
    };
    device(path).is_some_and(|d| device(Path::new("/dev/null")) == Some(d))
}

/// `NUL` is the null device in every directory, in any case.
#[cfg(not(unix))]
fn is_null_device(path: &Path) -> bool {
    (path.file_name()).is_some_and(|name| name.eq_ignore_ascii_case("nul"))
}
