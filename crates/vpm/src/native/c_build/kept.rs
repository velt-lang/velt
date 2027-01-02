//! Bundles of C libraries kept by their key ([`super::key`]) for other checkouts: the same sources, flags,
//! zig and target give the same bytes in any directory, and a source that reads a file the key doesn't have
//! is refused ([`super::check_reads`]). A package's own `target` has a bundle for one checkout only.
//!
//! Not of a package with a Rust crate: its build script and cargo's configuration may read what is in no key.
//! So only a build says that a crate's DLL needs Visual C++'s redistributable
//! ([`CBuildRequest::needs_redistributable`]), and no bundle that was taken leaves that out.

use std::path::{Component, Path};

use sha2::{Digest, Sha256};

use super::tool::ZIG_LIB_DIR;
use super::{clean, contents_key, CBuildRequest};
use crate::native::{bundle, NativeLib};

/// Where bundles are kept: veltc's build cache, for this velt alone. The key doesn't say how a library is
/// built, what is linked how and for which version of the system: another velt may do that otherwise.
pub trait Kept {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn put(&self, key: &str, packed: &[u8]);
}

const HEADER: &[u8] = b"velt-c-bundle 1\n";

/// The bundle of `key` in `tmp`, if it is kept. Whatever is wrong with it, it is built.
pub(super) fn take(req: &CBuildRequest, key: &str, tmp: &Path) -> bool {
    let packed = store(req).and_then(|kept| kept.get(key));
    let unpacked = packed.is_some_and(|p| unpack(&p, tmp).is_some());
    let package = &req.manifest.package;
    let is_whole = unpacked
        && NativeLib::open(tmp, req.origin.clone()).is_ok_and(|lib| {
            let of = (&lib.meta.package, &lib.meta.version, &*lib.meta.target);
            of == (&package.name, &package.version, req.target)
        });
    if !is_whole {
        let _ = clean(tmp);
    }
    is_whole
}

/// What the key file beside a bundle that was taken has.
pub(super) fn taken(key: &str) -> String {
    format!("{key} taken")
}

/// Keeps the bundle in `dir`, built just now, under `key`: where no source changed since the key was made. The
/// library may be of the new text then, which this checkout's next build finds out by its new key; another
/// checkout, whose sources have the old one, never would.
pub(super) fn keep(req: &CBuildRequest, key: &str, dir: &Path) {
    let Some(kept) = store(req) else {
        return;
    };
    let is_of = contents_key(req, &|path| std::fs::read(path)).is_ok_and(|now| now == key);
    if let Some(packed) = is_of.then(|| pack(dir)).flatten() {
        kept.put(key, &packed);
    }
}

fn store<'a>(req: &CBuildRequest<'a>) -> Option<&'a dyn Kept> {
    let mut libraries = req.manifest.c_source_libraries(req.target);
    let crates = libraries.any(|(_, l)| l.for_target(req.target).crate_dir.is_some());
    // Another library directory of zig's has another C library.
    let own_zig = std::env::var_os(ZIG_LIB_DIR).is_none();
    req.kept.filter(|_| !crates && own_zig)
}

/// [`HEADER`], the SHA-256 of what follows, and each file: the lengths of its name and its contents, and
/// these.
fn pack(dir: &Path) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    for name in bundle::list_files(dir).ok()? {
        let contents = std::fs::read(dir.join(&name)).ok()?;
        body.extend((name.len() as u64).to_le_bytes());
        body.extend((contents.len() as u64).to_le_bytes());
        body.extend(name.as_bytes());
        body.extend(&contents);
    }
    let hash = Sha256::digest(&body);
    Some([HEADER, hash.as_slice(), &body].concat())
}

/// The files of `packed` in `dir`; `None` when it isn't whole, or names a file elsewhere.
fn unpack(packed: &[u8], dir: &Path) -> Option<()> {
    let (hash, mut body) = packed.strip_prefix(HEADER)?.split_at_checked(32)?;
    (Sha256::digest(body).as_slice() == hash).then_some(())?;
    let mut take = |n: usize| {
        let (part, rest) = body.split_at_checked(n)?;
        body = rest;
        Some(part)
    };
    let number = |bytes: &[u8]| usize::try_from(u64::from_le_bytes(bytes.try_into().ok()?)).ok();
    while let Some(length) = take(8) {
        let (name, contents) = (number(length)?, number(take(8)?)?);
        let name = Path::new(std::str::from_utf8(take(name)?).ok()?);
        let below = name.components().all(|c| matches!(c, Component::Normal(_)));
        let file = below.then(|| dir.join(name))?;
        std::fs::create_dir_all(file.parent()?).ok()?;
        std::fs::write(file, take(contents)?).ok()?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_is_unpacked_as_it_was_or_not_at_all() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("made");
        for (name, contents) in [
            ("native.json", "{}"),
            ("shared/a.so", "\0shared"),
            ("static/a.a", ""),
        ] {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), contents).unwrap();
        }
        std::fs::write(dir.join("left"), "no file of a bundle").unwrap();
        let packed = pack(&dir).unwrap();
        let to = tmp.path().join("taken");
        unpack(&packed, &to).unwrap();
        assert_eq!(
            bundle::list_files(&to).unwrap(),
            bundle::list_files(&dir).unwrap()
        );
        assert_eq!(std::fs::read(to.join("shared/a.so")).unwrap(), b"\0shared");
        assert!(!to.join("left").exists());
        for cut in 0..packed.len() {
            assert!(unpack(&packed[..cut], &to).is_none(), "cut at {cut}");
        }
        for at in 0..packed.len() {
            let mut damaged = packed.clone();
            damaged[at] ^= 1;
            assert!(unpack(&damaged, &to).is_none(), "damaged at {at}");
        }
    }

    #[test]
    fn a_name_that_leads_elsewhere_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["../out", "/out", "shared/../../out"] {
            let mut body = Vec::new();
            body.extend((name.len() as u64).to_le_bytes());
            body.extend(1u64.to_le_bytes());
            body.extend(name.as_bytes());
            body.push(b'x');
            let packed = [HEADER, Sha256::digest(&body).as_slice(), &body].concat();
            assert!(unpack(&packed, &tmp.path().join("in")).is_none(), "{name}");
        }
        assert!(!tmp.path().join("out").exists());
    }
}
