//! What tells that a file is as it was without reading it ([`of`]), for what is kept beside a digest
//! of its contents: large files that every build asks for (a C library's sources and headers) are
//! read again only when this changed.

use std::fs::Metadata;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// `file`'s size and time of modification, its number, and the time of its last change of any kind,
/// which a tool that sets the first time back (an unpacked archive, `cp -p`, `touch -r`) can't set.
/// `None` for one that isn't there, and for one changed just now, by the later of the two times: two
/// writes within a tick of the file system's clock leave the same ones
/// ([`crate::probe::is_settled`]). `None` too where the file system has no such time (FAT).
pub fn of(file: &Path) -> Option<String> {
    let meta = std::fs::metadata(file).ok()?;
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let time = time.as_nanos();
    let (number, changed) = last_change(file, &meta)?;
    let settled = crate::probe::is_settled(time.max(changed));
    settled.then(|| format!("{} {time} {number} {changed}", meta.len()))
}

/// The number of `file` on its disk and the time of its last change, in nanoseconds since 1970.
#[cfg(unix)]
fn last_change(_: &Path, meta: &Metadata) -> Option<(u64, u128)> {
    use std::os::unix::fs::MetadataExt;
    let seconds = u128::try_from(meta.ctime()).ok()?;
    let nanos = u128::try_from(meta.ctime_nsec()).ok()?;
    Some((meta.ino(), seconds * 1_000_000_000 + nanos))
}

#[cfg(windows)]
fn last_change(file: &Path, _: &Metadata) -> Option<(u64, u128)> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_READ_ATTRIBUTES,
    };
    // Its attributes alone: a file another program writes can be opened for them.
    let mut options = std::fs::OpenOptions::new();
    let file = options.access_mode(FILE_READ_ATTRIBUTES).open(file).ok()?;
    let handle = file.as_raw_handle();
    let mut basic = FILE_BASIC_INFO::default();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for as long as `file` is, and each call writes the structure it is
    // given, whose size the first is told.
    let known = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileBasicInfo,
            (&raw mut basic).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        ) != 0
            && GetFileInformationByHandle(handle, &raw mut info) != 0
    };
    /// 1970 in the system's time: hundreds of nanoseconds since 1601.
    const EPOCH: i64 = 116_444_736_000_000_000;
    let changed = known.then(|| basic.ChangeTime.checked_sub(EPOCH))??;
    let number = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    // 0 where there is none, which is before 1970.
    Some((number, u128::try_from(changed).ok()? * 100))
}

#[cfg(not(any(unix, windows)))]
fn last_change(_: &Path, _: &Metadata) -> Option<(u64, u128)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// A file written just now is not known by its state, also with its time set back, as a tool that
    /// keeps times leaves it.
    #[test]
    fn a_file_changed_just_now_has_no_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.h");
        assert_eq!(of(&path), None);
        std::fs::write(&path, "int a;\n").unwrap();
        assert_eq!(of(&path), None);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        drop(file);
        assert_eq!(of(&path), None);
    }
}
