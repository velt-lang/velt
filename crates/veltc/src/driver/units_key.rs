//! The key std's unit is kept on disk under (`VELT_UNITS_DISK`, velt_sema `units::disk`).

use super::{loader, CheckScope, Session};

/// With std checked as a unit of its own (`VELT_UNITS=2`) and kept on disk (`VELT_UNITS_DISK`),
/// the key of this compiler and std's sources that std's unit is kept under (velt_sema
/// `units::disk`): std's modules by path, so every program's load gives the same key.
pub(super) fn units_std_key(
    sess: &Session,
    scope: &CheckScope,
    loaded: &loader::Loaded,
) -> Option<u64> {
    let on = scope.units
        && std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2")
        && std::env::var_os("VELT_UNITS_DISK").is_some();
    if !on {
        return None;
    }
    let mut std: Vec<&velt_sema::SourceModule> =
        loaded.modules.iter().filter(|m| m.is_std).collect();
    std.sort_by(|a, b| a.path.cmp(&b.path));
    let mut h = velt_build_cache::KeyHasher::new();
    h.part(&crate::build_cache::compiler_identity().0);
    for m in std {
        h.part(m.path.as_bytes());
        // By the hash of its contents: std's snapshot keeps it for each file it serves (hashing
        // every std file's text again was 3% of a hello world's check), and a file read from disk
        // is hashed the same way, so both give the same key.
        let file = sess.sm.get(m.file);
        let hash = (loaded.state.std_file_hash(&file.path))
            .unwrap_or_else(|| vpm::probe::content_hash(file.src.as_bytes()));
        h.part(hash.as_bytes());
    }
    let key = h.finish().0;
    Some(u64::from_le_bytes(key[..8].try_into().ok()?))
}
