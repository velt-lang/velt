//! std's unit kept on disk between processes (`VELT_UNITS=2` with `VELT_UNITS_DISK=<dir>`, or
//! `VELT_UNITS=auto` with the directory of `super::at`, #2943): a check whose driver gives a key
//! of the compiler and std's sources (`CheckOptions::std_key`) loads std's unit from `<dir>` instead of checking std, and saves the
//! unit its std's stage made there when there was none. The key is the driver's with what std's
//! stage takes of the program: the options it reads and the four flags of the source scans
//! (`Found`), and the encoding's format. A unit that does not decode (another format, damaged
//! bytes: its checksum) is a miss, and std is checked and saved again.

use std::path::{Path, PathBuf};

use crate::ctx::Ctx;
use crate::units::at::units_say;
use crate::units::codec;
use crate::{CheckOptions, SourceModule};
use bytes::Bytes;

pub(crate) mod bytes;

/// Where std's unit for this check is kept: `None` when the driver gave no key or
/// units are not kept (`super::at`). `voids`: the program keeps the `void` members of its unions
/// (`Ctx::void_members_kept`), which a type of a package in the unit may have, and none of std's.
/// `modules` are the check's, after the source rewrites.
pub(crate) fn path(
    opts: CheckOptions,
    voids: bool,
    modules: &[SourceModule],
    digests: &Digests,
) -> Option<PathBuf> {
    let packages = packages_key(modules, digests);
    let std_key = match packages {
        Some(_) => super::at::own_key(opts.std_key?),
        None => opts.std_key?,
    };
    let voids = voids && super::at::may_have_packages();
    let mut h = rustc_hash::FxHasher::default();
    std::hash::Hash::hash(&(std_key, opts.eager_std, opts.jit, voids), &mut h);
    std::hash::Hash::hash(codec::FORMAT.as_slice(), &mut h);
    let key = std::hash::Hasher::finish(&h);
    let packages = packages.map_or(String::new(), |k| format!("-{k:032x}"));
    super::at::path(std_key, &format!("{key:016x}{packages}.unit"))
}

/// Why no unit is at the [`path`] of `found`, for `VELT_UNITS_SAY`: `velt cache warm` makes the
/// unit of the programs that do none of what it stands for.
pub(crate) fn missing(found: [bool; 5]) -> String {
    let does = [
        "makes objects without a prototype",
        "defines accessors of an object",
        "reads a `constructor`",
        "calls a `throw` method",
        "has a union with a promise of one of its types",
    ];
    let does: Vec<&str> = (found.iter().zip(does))
        .filter_map(|(f, what)| f.then_some(what))
        .collect();
    match does.is_empty() {
        true => "std's unit for this check is not on disk".into(),
        false => format!("the program {}: no unit for that", does.join(", ")),
    }
}

/// What the unit with the program's packages in it ([`super::at::packages`]) is kept under besides
/// std's key: each module of them as the check reads it, with its place in its package, what its
/// imports resolved to and where its state lives. The syntax is taken after the source rewrites
/// and the program's `define`s, so what the program changes in a package's code changes the key.
/// `None` for a check whose unit is std's alone.
fn packages_key(modules: &[SourceModule], digests: &Digests) -> Option<u128> {
    use std::hash::{Hash, Hasher};
    let first = super::at::first_unit(modules);
    let mut packages: Vec<usize> = (0..modules.len())
        .filter(|&i| first[i] && !modules[i].is_std)
        .collect();
    if packages.is_empty() {
        return None;
    }
    packages.sort_by(|&a, &b| modules[a].path.cmp(&modules[b].path));
    digests.0.borrow_mut().resize(modules.len(), None);
    let mut halves = [0u8, 1].map(|half| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write_u8(half);
        h
    });
    for i in packages {
        let digest = *digests.0.borrow_mut()[i].get_or_insert_with(|| module_digest(&modules[i]));
        halves.iter_mut().for_each(|h| digest.hash(h));
    }
    let [a, b] = halves.map(|h| u128::from(h.finish()));
    Some(a << 64 | b)
}

/// The digests of the packages' modules in one check, by the modules' numbers: each is made once,
/// however many units on disk the check compares itself with ([`part`]).
#[derive(Default)]
pub(crate) struct Digests(std::cell::RefCell<Vec<Option<[u64; 2]>>>);

/// All of a package's module that a unit with it depends on ([`packages_key`]).
fn module_digest(m: &SourceModule) -> [u64; 2] {
    use std::hash::{Hash, Hasher};
    let code = velt_syntax::encode_module(&m.ast, m.file);
    [0u8, 1].map(|half| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write_u8(half);
        (&m.path, &m.package, &*m.imports, &m.jsx_runtime).hash(&mut h);
        (m.worker_class as u8, code.as_slice()).hash(&mut h);
        h.finish()
    })
}

/// At most so many units on disk are looked at for one with a part of the packages: the last used ones.
const LOOKED_AT: usize = 16;

/// The modules of packages, by their paths, of the unit on disk that has the most of this program's in it and
/// none it doesn't have, when there is none at `all`, the [`path`] of the unit with all of them. The others are
/// checked with the program then (`at::take_part`).
///
/// The names a unit has at its head only say where to look: the unit is this program's when its file has the name that
/// [`path`] gives for those modules *as this program loaded them*, as with any unit. A part whose
/// modules import one outside it is none (`at::first_unit`).
///
/// No part is tried again for a program that was refused with one ([`super::made::refuse_part`]).
pub(crate) fn part(
    all: &Path,
    opts: CheckOptions,
    voids: bool,
    modules: &[SourceModule],
    digests: &Digests,
) -> Option<std::collections::BTreeSet<String>> {
    let (std, _) = all.file_stem()?.to_str()?.split_once('-')?;
    if super::made::part_refused(all) {
        return None;
    }
    let mut units: Vec<(std::time::SystemTime, PathBuf)> = (std::fs::read_dir(all.parent()?)
        .ok()?)
    .flatten()
    .filter(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        name.starts_with(&format!("{std}-")) && name.ends_with(".unit")
    })
    .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
    .collect();
    units.sort_unstable_by(|a, b| b.cmp(a));
    let mine: rustc_hash::FxHashMap<&str, bool> = (modules.iter())
        .map(|m| (m.path.as_str(), !m.is_std && m.package.is_some()))
        .collect();
    let mut parts: Vec<(std::collections::BTreeSet<String>, PathBuf)> = (units.into_iter())
        .take(LOOKED_AT)
        .filter_map(|(_, path)| {
            let paths = codec::unit_module_paths(&bytes::open(&path)?)?;
            // One of std's that the program lacks is asked for as with any unit ([`load`]).
            let known: Vec<(String, bool)> = (paths.into_iter())
                .filter(|p| !p.starts_with("std/"))
                .map(|p| Some((mine.get(p.as_str()).copied()?, p)))
                .map(|p| p.map(|(of_package, p)| (p, of_package)))
                .collect::<Option<_>>()?;
            let part = known.into_iter().filter(|(_, of)| *of).map(|(p, _)| p);
            Some((part.collect(), path))
        })
        .filter(|(part, _): &(std::collections::BTreeSet<String>, _)| !part.is_empty())
        .collect();
    // The same choice each time, whichever was used last, as long as there are no more than are looked at.
    parts.sort_unstable_by(|(a, p), (b, q)| (b.len(), p).cmp(&(a.len(), q)));
    parts.into_iter().find_map(|(part, at)| {
        super::at::take_part(part.clone());
        (path(opts, voids, modules, digests).as_deref() == Some(&at)).then_some(part)
    })
}

/// Can the program change what is made of the modules of the unit checked before it? Then its check
/// neither loads that unit from disk nor keeps the one it makes: the key ([`path`]) is of the
/// unit's sources, not of what a program adds to them. A program does when it
/// - adds to an interface of a module of the unit (`declare module "…" { interface … }`:
///   `interface_merge` adds the members, and imports of the program's types, to that module);
/// - has a class of a name std's overload rewrite looks up (`overloads::reaches_std`);
/// - with packages in the unit, defines a symbol brand or a global namespace: a package's type may
///   have the brand's key, and a package may name the namespace, where std has and names neither.
///
/// What else a body of the unit reads of the program is noted with it (`super::asked`): the keys
/// `Object.defineProperty` is given, the brands' keys a spread leaves out.
///
/// The keys a program writes directly (`Brands::direct`, every `o[k] = v`) are read only by the
/// check of a `defineProperty` call: a unit whose check read them says so
/// (`Summaries::reads_direct_writes`), and such a unit is neither served to nor kept by a program
/// with any ([`direct_writes_differ`]).
///
/// The other source rewrites make a module's code from that module alone, or leave the unit's
/// modules as they are. `modules` are the load's, before the rewrites. With `VELT_UNITS_DISK`
/// set, a program that does says which of these it is.
pub(crate) fn shaped_by_program(
    modules: &[SourceModule],
    brands: &crate::defined_props::Brands,
    global_namespaces: &crate::namespaces::GlobalNamespaces,
    facts: Option<&super::std_facts::StdFacts>,
) -> bool {
    let unit = super::at::first_unit(modules);
    let packages = super::at::may_have_packages();
    // A module a rewrite added (`module_chunks`) is the program's.
    let outside = |m: usize| packages && !unit.get(m).copied().unwrap_or(false);
    let why = match () {
        _ if brands.sites.iter().any(|b| outside(b.module)) => Some("defines a symbol brand"),
        _ if (global_namespaces.values().flatten()).any(|&m| outside(m)) => {
            Some("defines a global namespace")
        }
        _ => shaped_why(modules, &unit, facts),
    };
    if let Some(why) = why {
        if super::at::dir().is_some() {
            units_say(format_args!(
                "std's unit not kept on disk: the program {why}"
            ));
        }
    }
    why.is_some()
}

/// [`shaped_by_program`], for what else holds of std's own check alone (`crate::std_known`).
pub(crate) fn shapes_std(modules: &[SourceModule]) -> bool {
    let std: Vec<bool> = modules.iter().map(|m| m.is_std).collect();
    shaped_why(modules, &std, None).is_some()
}

/// Which of [`shaped_by_program`]'s reasons that a rewrite gives the program has.
fn shaped_why(
    modules: &[SourceModule],
    unit: &[bool],
    facts: Option<&super::std_facts::StdFacts>,
) -> Option<&'static str> {
    if crate::interface_merge::augments(modules, unit) {
        return Some("adds to an interface of the unit's");
    }
    let class = crate::overloads::reaches_std(modules, facts.map(|f| &f.lookups));
    class.then_some("has a class named as one std's overloads look up")
}

/// Does std's unit `cx` depend on the program's direct writes, which `brands` has? Then it is
/// not served to this program, nor kept from its check ([`shaped_by_program`]).
pub(crate) fn direct_writes_differ(cx: &Ctx, brands: &crate::defined_props::Brands) -> bool {
    let differ = cx.unit_sums.reads_direct_writes && !brands.direct.is_empty();
    if differ && super::at::dir().is_some() {
        units_say(format_args!(
            "std's unit not kept on disk: std's check read the program's direct writes"
        ));
    }
    differ
}

/// The last unit that didn't decode ([`load`]).
static REFUSED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The file of the last unit on disk that didn't decode, since the last call: its check was made
/// without it.
pub fn units_take_refused_file() -> Option<PathBuf> {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// std's unit from `path`, over std's `modules` (a load's, in any order), its AST in `arena`,
/// with where each of its modules is in `modules` (its own order is the one it was saved with)
/// and the unit to decode again ([`OnDisk`]); `None` when there is none or it does not
/// decode.
///
/// # Safety
///
/// `arena` must outlive the context returned and every copy of it (`codec::Arena`).
pub(crate) unsafe fn load<'m>(
    path: &Path,
    arena: &codec::Arena,
    modules: &[&'m SourceModule],
) -> Option<(Ctx<'m>, Vec<usize>, OnDisk)> {
    let t = std::time::Instant::now();
    let bytes = std::rc::Rc::new(bytes::open(path)?);
    let by_path: rustc_hash::FxHashMap<&str, usize> = (modules.iter().enumerate())
        .map(|(i, m)| (m.path.as_str(), i))
        .collect();
    let at: Option<Vec<usize>> = (codec::unit_module_paths(&bytes).unwrap_or_default().iter())
        .map(|p| by_path.get(p.as_str()).copied())
        .collect();
    let at = at.filter(|at| at.len() == modules.len());
    let ordered = (at.iter().flatten()).map(|&i| modules[i]).collect();
    // SAFETY: the caller keeps `arena` alive longer than the context.
    let cx = at
        .is_some()
        .then(|| unsafe { codec::decode_unit(&bytes, arena, ordered) })
        .flatten();
    units_say(format_args!(
        "std's unit {} from disk ({} bytes, {:.1} ms)",
        if cx.is_some() { "loaded" } else { "refused" },
        bytes.len(),
        t.elapsed().as_secs_f64() * 1e3,
    ));
    if cx.is_none() {
        *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_path_buf());
    }
    let (cx, opened) = cx?;
    let on_disk = OnDisk {
        bytes,
        opened: Some(opened),
    };
    let at = at?;
    super::made::have_at(path);
    note_used(path);
    Some((cx, at, on_disk))
}

/// The unit at `path` serves a check: its time says when it last did, by the minute, for the driver
/// to keep those in use (veltc `units_dir`): somebody who edits a package has a unit made every few minutes. One that can't be written keeps its time.
fn note_used(path: &Path) {
    const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);
    let modified = std::fs::metadata(path).and_then(|m| m.modified());
    if modified.is_ok_and(|t| t.elapsed().is_ok_and(|a| a > MINUTE)) {
        let _ = (std::fs::File::options().write(true).open(path))
            .and_then(|f| f.set_modified(std::time::SystemTime::now()));
    }
}

/// std's unit as [`load`] read it or [`save`] wrote it, to decode again for a later round of the
/// app's check, which costs less than copying the context (`units: copy std`).
pub(crate) struct OnDisk {
    bytes: std::rc::Rc<Bytes>,
    /// What the first decode found, which the later ones share: the declarations are decoded once
    /// however many rounds there are.
    opened: Option<codec::Opened>,
}

impl OnDisk {
    /// The unit again, over the same `modules` (in the unit's order).
    pub(crate) fn decode<'m>(&mut self, modules: Vec<&'m SourceModule>) -> Ctx<'m> {
        let decoded = match &self.opened {
            // SAFETY: the arena of a unit that loads is never freed (`whole_check`, and below).
            Some(opened) => unsafe { opened.decode(modules) },
            None => {
                let arena: &'static codec::Arena = Box::leak(Box::default());
                // SAFETY: the arena is never freed.
                let first = unsafe { codec::decode_unit(&self.bytes, arena, modules) };
                first.map(|(cx, opened)| {
                    self.opened = Some(opened);
                    cx
                })
            }
        };
        decoded.expect("ICE: std's unit no longer decodes from the bytes it decoded from")
    }
}

/// Keep std's unit `cx` at `path`, whole: written to a temporary file, then renamed into place,
/// so a check that reads it meanwhile reads the old unit or the new one. Not in a toolchain's
/// directory (`at::read_only`). Gives the unit as it is there.
pub(crate) fn save(path: &Path, cx: &Ctx) -> OnDisk {
    super::at::say_taken(cx);
    let bytes = std::rc::Rc::new(Bytes::from(codec::encode_unit(cx)));
    if super::at::read_only(path) {
        return OnDisk {
            bytes,
            opened: None,
        };
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = path
        .parent()
        .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
        && std::fs::write(&tmp, &**bytes).is_ok()
        && std::fs::rename(&tmp, path).is_ok();
    match written {
        true => super::made::have_at(path),
        false => super::made::have(false),
    }
    match written {
        true => super::at::units_say(format_args!("std's unit written to disk")),
        false => _ = std::fs::remove_file(&tmp),
    }
    OnDisk {
        bytes,
        opened: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn a_unit_that_serves_a_check_is_the_last_used_one_within_a_minute() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.unit");
        let age_after = |was: u64| {
            let file = std::fs::File::create(&path).unwrap();
            let time = SystemTime::now() - Duration::from_secs(was);
            file.set_modified(time).unwrap();
            note_used(&path);
            let now = std::fs::metadata(&path).unwrap().modified().unwrap();
            now.elapsed().unwrap_or_default().as_secs()
        };
        assert!(age_after(120) < 60);
        // Not written for each check.
        assert!(age_after(30) >= 30);
    }
}
