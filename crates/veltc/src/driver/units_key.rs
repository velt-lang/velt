//! The key std's unit is kept on disk under (`VELT_UNITS_DISK`, velt_sema `units::disk`).

use super::{loader, CheckScope, Session};

/// With std checked as a unit of its own (`VELT_UNITS=2`) and kept on disk (`VELT_UNITS_DISK`),
/// the key of this compiler, the build's conditions and std's sources that std's unit and the
/// facts with it are kept under (velt_sema `units::disk`): a build for another target has other
/// modules of std (the conditions select each `#name`'s variant), so a unit of its own. Every file of the standard library ([`super::all_std::std_files`], each
/// `#name` variant too) by its path below the std root and the hash of its contents, whatever
/// the load has of std, so a check that loads all of std and one with stubs of what the program
/// does not reach ([`CheckScope::std_stubs`]) give the same key. Found once per session.
pub(super) fn units_std_key(
    sess: &mut Session,
    scope: &CheckScope,
    loaded: &loader::Loaded,
) -> Option<u64> {
    let on = scope.units
        && std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2")
        && std::env::var_os("VELT_UNITS_DISK").is_some();
    if !on {
        return None;
    }
    if let Some(key) = sess.units_key {
        return Some(key);
    }
    let std = loader::std_root()?;
    let files = super::all_std::std_files_once(sess, &std).ok()?;
    // `VELT_UNITS_KEY_TRACE`: each file the key is of, with its hash.
    let trace = std::env::var_os("VELT_UNITS_KEY_TRACE").is_some();
    let mut h = velt_build_cache::KeyHasher::new();
    h.part(&crate::build_cache::compiler_identity().0);
    let conditions = loaded.state.conditions();
    h.part(&conditions.len().to_le_bytes());
    for condition in conditions {
        h.part(condition.as_bytes());
    }
    for file in files {
        let rel = file
            .strip_prefix(&std)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        // By the hash of its contents: std's snapshot keeps it with each file (hashing every std
        // file's text again was 3% of a hello world's check); a file it lacks or that changed is
        // read and hashed the same way, so both give the same key.
        let hash = loaded.state.std_file_hash_unread(&file)?;
        h.part(rel.as_bytes());
        h.part(hash.as_bytes());
        if trace {
            eprintln!("velt-units: key part {rel} {hash}");
        }
    }
    let key = h.finish().0;
    let key = u64::from_le_bytes(key[..8].try_into().ok()?);
    sess.units_key = Some(key);
    Some(key)
}
