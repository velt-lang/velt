//! A debug build's use of the std cache: objects already compiled, optimized, stand in for std
//! functions, and everything else goes on as in any debug build.
//!
//! A function whose key is in the cache becomes a declaration, and its object goes to the link. A
//! miss is no failure and costs nothing: the function stays in the program, and Cranelift compiles
//! it with the rest. A debug build never starts clang, which may not be installed. Only
//! `velt cache warm` stores objects (`VELT_STD_OBJECT_FILL`), and only where clang is available.
//!
//! The objects are placed before anything is taken out, so one that has gone from the cache
//! since it was found is one more miss, and no build has to start over.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use velt_build_cache::{Cache, Key, KeyHasher};
use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir;

use super::{compile, key, made, select, statics, stats, take_out, Place, KIND};
use crate::driver::BuildOptions;

/// What a debug build's objects are compiled with: the small functions they call. Calls of the
/// others stay calls in its code, as Cranelift compiles them.
const DEPTH: select::Depth = select::Depth::Small;

/// The parameter attributes a debug build's objects assume: the program's (only a release build
/// looks for objects compiled without the whole-program ones).
const PROGRAM: key::Assumed = key::Assumed::Program;

/// `VELT_STD_OBJECT_FILL`: compile misses with LLVM and store them (`velt cache warm`), where
/// clang is available.
pub(super) fn fill() -> bool {
    std::env::var_os("VELT_STD_OBJECT_FILL").is_some() && velt_codegen_llvm::find_clang().is_some()
}

/// Whether objects built for the target's default CPU run wherever this build's program does: the
/// program's CPU has everything the default requires.
pub(super) fn default_cpu_runs(opts: &BuildOptions, target: &str) -> bool {
    let backend = crate::backend::Backend::Cranelift;
    let required = |cpu| backend.required_features(target, cpu);
    match (required(opts.cpu.as_deref()), required(None)) {
        (Ok(program), Ok(default)) => default & !program == 0,
        _ => false,
    }
}

/// Take what the cache holds out of `program` (lowered, not optimized): the objects to link.
pub(in crate::driver) fn serve(
    program: &mut vir::Program,
    opts: &BuildOptions,
    cg: &velt_codegen_cl::CodegenOptions,
    place: &Place,
) -> Vec<PathBuf> {
    let Some(cache) = crate::build_cache::cache() else {
        return vec![];
    };
    let fill = fill();
    if !(fill || cache.has_files(KIND)) || !default_cpu_runs(opts, &cg.target) {
        return vec![];
    }
    // A fill looks for all, and compiles those that are missing.
    let made = (!fill).then(|| made::symbols(cache, &cg.target));
    if made.as_ref().is_some_and(HashSet::is_empty) {
        return vec![];
    }
    match &made {
        Some(made) if !stats() => select::unpack_named(program, made, DEPTH),
        _ => program.unpack(),
    }
    let helpers = velt_opt::debug_inlined(&program.funcs);
    let user_sites = select::user_sites(program);
    let rule = select::Rule::Debug {
        helpers: &helpers,
        thread_data: velt_codegen_cl::has_thread_local_data(&cg.target),
        user_sites: &user_sites,
    };
    let canon = Canon::new(program, Mode::Link);
    let names = statics::Names::new(program, &canon);
    if stats() {
        eprintln!(
            "velt: std cache: std statements by reason: {:?}",
            select::reasons(program, &names, rule)
        );
    }
    let inputs = key::Inputs::debug(&cg.target);
    let candidates: Vec<usize> = match &made {
        Some(made) => (select::named(program, made).into_iter())
            .filter(|&i| select::serves(program, &names, rule, i))
            .collect(),
        None => select::candidates(program, &names, rule),
    };
    let keys = keys_of(program, &canon, &inputs, &candidates);
    drop(canon);
    let mut found: Vec<(usize, PathBuf)> = vec![];
    let mut missing: Vec<(usize, Key)> = vec![];
    let looked = on_threads(&keys, |key| cache.look(KIND, key));
    let paths = cache.paths_of(KIND, &keys, looked);
    for ((i, key), path) in candidates.into_iter().zip(keys).zip(paths) {
        match path {
            Some(path) => found.push((i, path)),
            None => missing.push((i, key)),
        }
    }
    let misses = missing.len();
    let mut compiled = 0;
    if fill {
        let optimized = velt_codegen_cl::CodegenOptions {
            target: cg.target.clone(),
            optimize: true,
            cpu: None,
            library: false,
        };
        let missing = (missing.into_iter())
            .map(|(i, key)| (i, key, PROGRAM))
            .collect();
        let stored = compile_missing(program, &names, &optimized, cache, missing, DEPTH, false);
        compiled = stored.len();
        found.extend(stored);
        let symbols = found.iter().map(|(i, _)| program.funcs[*i].symbol.as_str());
        if !made::add(cache, &cg.target, symbols) {
            UNSTORED.fetch_add(compiled.max(1), Ordering::Relaxed);
        }
    }
    let catches = super::prebuilt_pair::catches(program);
    place.clear();
    let mut objects = vec![];
    let mut taken = vec![];
    for (i, path) in found {
        if let Ok(object) = place.put(objects.len(), &path, catches) {
            objects.push(object);
            taken.push(i);
        }
    }
    taken.sort_unstable();
    // Every set as keyed, before anything is exported: `inlinable` follows internal functions
    // only, and exporting one would hide it from the sets after.
    let linked: Vec<(usize, Vec<usize>)> = (taken.iter())
        .map(|&i| (i, select::inlinable(program, i, DEPTH)))
        .collect();
    for (_, set) in &linked {
        let reached = statics::reached(program, set);
        statics::export(program, &names, &reached);
    }
    take_out(program, &linked, DEPTH);
    if stats() {
        eprintln!(
            "velt: std cache: {} found, {compiled} compiled, {} left in the program",
            taken.len().saturating_sub(compiled),
            misses - compiled
        );
    }
    objects
}

/// Compile `missing` on their own for `cg`, with what `depth` compiles into them and the
/// parameter attributes each key says they assume, and store them: where each stored one is. One
/// that can't be compiled alone stays in the program. `release`: for release builds
/// ([`compile::each`]).
pub(super) fn compile_missing(
    program: &vir::Program,
    names: &statics::Names,
    cg: &velt_codegen_cl::CodegenOptions,
    cache: &Cache,
    missing: Vec<(usize, Key, key::Assumed)>,
    depth: select::Depth,
    release: bool,
) -> Vec<(usize, PathBuf)> {
    let programs = (missing.iter())
        .map(|&(i, _, assumed)| compile::program_of(program, i, names, depth, assumed))
        .collect();
    let objects = compile::each(programs, cg, release);
    let mut lost = 0;
    let stored = (missing.into_iter().zip(objects))
        .filter_map(|((i, key, _), object)| {
            let path = compile::store(cache, &key, &object.ok()?);
            lost += usize::from(path.is_none());
            Some((i, path?))
        })
        .collect();
    UNSTORED.fetch_add(lost, Ordering::Relaxed);
    stored
}

/// Objects this process compiled that the cache didn't take: a full disk, a directory it may not
/// write.
static UNSTORED: AtomicUsize = AtomicUsize::new(0);

/// What a build says, on stderr, that compiled objects the cache didn't take; `velt cache warm`
/// looks for the words ([`NOT_STORED`]).
pub(super) fn not_stored() -> Option<String> {
    let n = UNSTORED.swap(0, Ordering::Relaxed);
    (n > 0).then(|| format!("{n} of std's objects {NOT_STORED}"))
}

pub(crate) const NOT_STORED: &str = "could not be stored in the build cache";

/// `work` of each of `items`, in their order, by the compiler's threads.
fn on_threads<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    const CHUNK: usize = 32;
    let of = |_, part: &[T]| part.iter().map(&work).collect::<Vec<R>>();
    let jobs = velt_vir::parallel::jobs();
    let parts = velt_vir::parallel::map_chunks(items, CHUNK, 2 * CHUNK, jobs, of);
    parts.into_iter().flatten().collect()
}

/// `key::Inputs::key` of each of `functions` (`select::inlinable` and `select::declared`). What a
/// function adds to a key is worked out once: it is in the keys of everything that inlines it, and
/// a debug build asks for the key of every std function it reaches.
fn keys_of(
    program: &vir::Program,
    canon: &Canon,
    inputs: &key::Inputs,
    functions: &[usize],
) -> Vec<Key> {
    struct Sets {
        code: Vec<usize>,
        declared: Vec<usize>,
    }
    let sets = on_threads(functions, |&i| {
        let code = select::inlinable(program, i, DEPTH);
        let declared = select::declared(program, &code);
        Sets { code, declared }
    });
    let each = |of: fn(&Sets) -> &[usize]| {
        let mut all: Vec<usize> = sets.iter().flat_map(of).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let (code, declared) = (each(|s| &s.code), each(|s| &s.declared));
    let of_code = |&j: &usize| digest(&key::Code::of(&program.funcs[j], canon, PROGRAM));
    let of_declared = |&j: &usize| digest(&key::Code::declared(&program.funcs[j], PROGRAM));
    let by_function = |all: Vec<usize>, digests: Vec<Key>| -> HashMap<usize, Key> {
        all.into_iter().zip(digests).collect()
    };
    let digests = (
        on_threads(&code, of_code),
        on_threads(&declared, of_declared),
    );
    let (code, declared) = (
        by_function(code, digests.0),
        by_function(declared, digests.1),
    );
    (sets.iter())
        .map(|set| {
            let mut parts: Vec<Key> = set.code.iter().map(|j| code[j]).collect();
            parts.extend(set.declared.iter().map(|j| declared[j]));
            inputs.key_of_digests(&parts)
        })
        .collect()
}

fn digest(code: &key::Code) -> Key {
    let mut h = KeyHasher::new();
    h.part(code.symbol.as_bytes());
    h.part(code.text.as_bytes());
    h.part(code.attrs.as_bytes());
    h.finish()
}
