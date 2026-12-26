//! Compiling a module's functions on every core, through a cache of compiled code shared between
//! builds ([`CodeCache`]).
//!
//! Functions translate and compile on worker threads (module.rs, parallel.rs). Cranelift keys a cached
//! function by its IR with the names it refers to left out, so a function compiles once per
//! machine however many programs contain it (std's functions and generic instances); the key
//! covers the target and every setting, and Cranelift rejects entries of another version.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, PoisonError};

use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::isa::TargetIsa;
use cranelift_codegen::{CompiledCode, Context};
use foldhash::quality::FoldHasher;
use foldhash::SharedSeed;
use rustc_hash::FxHashMap;

use crate::CodegenResult;

/// Compiled code shared between builds, keyed by content (`velt_build_cache` keeps it on disk).
/// Lookups and inserts come from several threads at once.
pub trait CodeCache: Sync {
    /// The value stored under `key`, if any.
    fn get(&self, key: &[u8]) -> Option<Vec<u8>>;
    /// Store `value` under `key` (best effort: a cache that cannot store just misses later).
    fn put(&self, key: &[u8], value: &[u8]);
}

/// How the functions of one module were compiled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Functions taken from the cache.
    pub hits: usize,
    /// Functions compiled.
    pub misses: usize,
}

impl CacheStats {
    /// Add `other`'s counts.
    pub fn add(&mut self, other: CacheStats) {
        self.hits += other.hits;
        self.misses += other.misses;
    }

    /// The stats of items that were (`true`) or were not taken from the cache.
    pub fn of(hits: &[bool]) -> CacheStats {
        let found = hits.iter().filter(|&&h| h).count();
        CacheStats {
            hits: found,
            misses: hits.len() - found,
        }
    }
}

/// Compile `ctx`'s function, without the cache (the code stays in `ctx`); a cached compile is
/// [`compile_cached`].
pub(crate) fn compile_one(
    isa: &dyn TargetIsa,
    ctx: &mut Context,
    symbol: &str,
) -> CodegenResult<()> {
    let mut plane = ControlPlane::default();
    ctx.compile(isa, &mut plane)
        .map(|_| ())
        .map_err(|e| failed(e.func, symbol, e.inner))
}

/// The Cranelift that compiled the cached code. Its own key leaves the version out (its
/// `VersionMarker` hashes nothing), and an entry of another version is rejected and then never
/// replaced (the store keeps the first value of a key), so the version is in our key.
pub(crate) const CRANELIFT: &str = "cranelift-codegen 0.132.3";

/// Compile `ctx`'s function through `cache`, keyed by [`function_key`]: its code, and whether it
/// came from the cache. What `Context::compile_with_cache` does, with the key hashed by BLAKE3
/// instead of SHA-256 (its key was 14% of a warm debug build of a 3,000-function program, every
/// one a hit). The code is returned rather than kept in `ctx` (Cranelift keeps that field to
/// itself), so the callers take it from here.
pub(crate) fn compile_cached(
    isa: &dyn TargetIsa,
    ctx: &mut Context,
    symbol: &str,
    cache: &dyn CodeCache,
) -> CodegenResult<(CompiledCode, bool)> {
    use cranelift_codegen::incremental_cache::{serialize_compiled, try_finish_recompile};
    // Before `compile_stencil` optimizes the function in place, as Cranelift keys it.
    let key = store_key(CRANELIFT, &function_key(isa, &ctx.func));
    if let Some(blob) = cache.get(&key) {
        // An entry that doesn't decode (another Cranelift, a damaged file) is compiled again.
        if let Ok(code) = try_finish_recompile(&ctx.func, &blob) {
            return Ok((code, true));
        }
    }
    let mut plane = ControlPlane::default();
    // `compile_stencil` is public for tests and fuzzing in Cranelift; it is what
    // `compile_with_cache` runs on a miss.
    let stencil = ctx
        .compile_stencil(isa, &mut plane)
        .map_err(|e| failed(&ctx.func, symbol, e))?;
    let (stencil, blob) = serialize_compiled(stencil);
    if let Ok(blob) = blob {
        cache.put(&key, &blob);
    }
    Ok((stencil.apply_params(&ctx.func.params), false))
}

/// The code of a program's functions by their IR, while it is compiled: a generic function's instances
/// and closures often are the same IR (a quarter of a server's functions). For the functions stored
/// under the key of their lowered code (ready.rs), which aren't in a [`CodeCache`].
#[derive(Default)]
pub(crate) struct Twins(Mutex<FxHashMap<u128, Vec<u8>>>);

/// Two hashes of 64 bits side by side, each with constants of its own: for the millions of small
/// numbers in a program's IR, and only while it is compiled (nothing stored goes by them).
struct Wide(FoldHasher<'static>, FoldHasher<'static>);

impl Wide {
    fn new() -> Wide {
        static SEEDS: [SharedSeed; 2] = [SharedSeed::from_u64(1), SharedSeed::from_u64(2)];
        let [a, b] = [0, 1].map(|i| FoldHasher::with_seed(i as u64 + 1, &SEEDS[i]));
        Wide(a, b)
    }
}

macro_rules! both {
    ($($write:ident $t:ty),*) => {
        $(#[inline]
        fn $write(&mut self, n: $t) {
            self.0.$write(n);
            self.1.$write(n);
        })*
    };
}

impl Hasher for Wide {
    fn finish(&self) -> u64 {
        self.0.finish()
    }
    both!(write &[u8], write_u8 u8, write_u16 u16, write_u32 u32, write_u64 u64, write_usize usize);
}

impl Twins {
    /// `ctx`'s function compiled, and whether the program has another of the same IR whose code this
    /// is. Of what Cranelift keys by, all but the ISA goes in: the caller names it (`isa_number`).
    pub(crate) fn compile(
        &self,
        (isa, isa_number): (&dyn TargetIsa, u8),
        ctx: &mut Context,
        symbol: &str,
    ) -> CodegenResult<(CompiledCode, bool)> {
        use cranelift_codegen::incremental_cache::{serialize_compiled, try_finish_recompile};
        let mut h = Wide::new();
        h.write_u8(isa_number);
        ctx.func.stencil.hash(&mut h);
        let key = u128::from(h.0.finish()) << 64 | u128::from(h.1.finish());
        let of = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(blob) = of().get(&key).cloned() {
            if let Ok(code) = try_finish_recompile(&ctx.func, &blob) {
                return Ok((code, true));
            }
        }
        let mut plane = ControlPlane::default();
        let stencil = ctx
            .compile_stencil(isa, &mut plane)
            .map_err(|e| failed(&ctx.func, symbol, e))?;
        let (stencil, blob) = serialize_compiled(stencil);
        if let Ok(blob) = blob {
            of().insert(key, blob);
        }
        Ok((stencil.apply_params(&ctx.func.params), false))
    }
}

/// The keys [`compile_cached`] makes: BLAKE3 of what Cranelift's own key hashes. Different from
/// those of `compile_with_cache` (SHA-256), so an old entry is never taken for a new one.
const KEY_KIND: &[u8] = b"velt-blake3-1";

/// The store's key of a function whose [`function_key`] is `hash`, compiled by `cranelift`: its
/// version is in the key, since its own key leaves it out ([`CRANELIFT`]).
fn store_key(cranelift: &str, hash: &[u8; 32]) -> Vec<u8> {
    [cranelift.as_bytes(), b"\0", KEY_KIND, b"\0", hash].concat()
}

/// BLAKE3 of what Cranelift's `incremental_cache::CacheKey` hashes for `func` on `isa`: the
/// function's stencil (its IR without the names it refers to, with the version marker) and the
/// target's name, triple, flags and ISA flags. The same contents as Cranelift's key, so a hit is
/// exactly what Cranelift would have taken; buffered, so the hash runs once over the whole.
fn function_key(isa: &dyn TargetIsa, func: &cranelift_codegen::ir::Function) -> [u8; 32] {
    *blake3::hash(&key_bytes(isa, func)).as_bytes()
}

/// The bytes [`function_key`] hashes: what Cranelift's `CacheKey` feeds its hasher, in order
/// (a test checks SHA-256 of them is Cranelift's own `compute_cache_key`, so a Cranelift that
/// adds to its key fails the test instead of sharing code built for other settings).
fn key_bytes(isa: &dyn TargetIsa, func: &cranelift_codegen::ir::Function) -> Vec<u8> {
    struct Bytes(Vec<u8>);
    // The bytes `write` gets of a number by default, without its call: a program's functions give
    // millions of them, which was a quarter of the time a key takes.
    macro_rules! numbers {
        ($($write:ident $t:ty),*) => {
            $(#[inline]
            fn $write(&mut self, n: $t) {
                self.0.extend(n.to_ne_bytes());
            })*
        };
    }
    impl Hasher for Bytes {
        fn finish(&self) -> u64 {
            // Only `write` is called: a `Hash` impl feeds a hasher, it doesn't read it.
            0
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
        numbers!(write_u8 u8, write_u16 u16, write_u32 u32, write_u64 u64, write_usize usize);
    }
    let mut b = Bytes(Vec::with_capacity(16 << 10));
    func.stencil.hash(&mut b);
    isa.name().hash(&mut b);
    isa.triple().hash(&mut b);
    isa.flags().hash(&mut b);
    isa.isa_flags_hash_key().hash(&mut b);
    b.0
}

/// A compile error of `func` as the build reports it.
fn failed(
    func: &cranelift_codegen::ir::Function,
    symbol: &str,
    e: cranelift_codegen::CodegenError,
) -> String {
    match e {
        cranelift_codegen::CodegenError::Verifier(errs) => {
            let msg = cranelift_codegen::print_errors::pretty_verifier_error(func, None, errs);
            format!("codegen: compiling function `{symbol}` failed: {msg}")
        }
        other => format!("codegen: compiling function `{symbol}` failed: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Map(Mutex<std::collections::HashMap<Vec<u8>, Vec<u8>>>);

    impl CodeCache for Map {
        fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
            self.0.lock().unwrap().get(key).cloned()
        }

        fn put(&self, key: &[u8], value: &[u8]) {
            self.0
                .lock()
                .unwrap()
                .entry(key.to_vec())
                .or_insert(value.to_vec());
        }
    }

    /// After a Cranelift upgrade, code the old one compiled is a miss, and the new code is
    /// stored and then found.
    #[test]
    fn another_cranelift_misses_then_stores_its_own() {
        let map = Map::default();
        let f = [7u8; 32];
        map.put(&store_key("cranelift-codegen 1.0.0", &f), b"old code");
        let new = store_key("cranelift-codegen 1.0.1", &f);
        assert_eq!(map.get(&new), None);
        map.put(&new, b"new code");
        assert_eq!(map.get(&new).as_deref(), Some(&b"new code"[..]));
    }

    /// A function returning nothing, for keys.
    fn empty_fn() -> cranelift_codegen::ir::Function {
        use cranelift_codegen::ir::{Function, InstBuilder, Signature, UserFuncName};
        use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
        let sig = Signature::new(cranelift_codegen::isa::CallConv::SystemV);
        let mut f = Function::with_name_signature(UserFuncName::default(), sig);
        let mut ctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut f, &mut ctx);
        let entry = b.create_block();
        b.switch_to_block(entry);
        b.seal_block(entry);
        b.ins().return_(&[]);
        b.finalize();
        f
    }

    fn isa(optimize: bool, cpu: Option<&str>) -> cranelift_codegen::isa::OwnedTargetIsa {
        crate::isa::make_isa("x86_64-unknown-linux-gnu", cpu, optimize, false).unwrap()
    }

    /// The key hashes exactly what Cranelift's own key does: SHA-256 over the same bytes is
    /// Cranelift's `compute_cache_key`. A Cranelift that adds to its key fails here, rather
    /// than having velt reuse code compiled for other settings.
    #[test]
    fn the_key_holds_what_cranelifts_key_holds() {
        use sha2::Digest as _;
        for f in [empty_fn(), full_fn()] {
            for isa in [
                isa(false, None),
                isa(true, None),
                isa(false, Some("x86-64-v3")),
            ] {
                let ours: [u8; 32] = sha2::Sha256::digest(key_bytes(&*isa, &f)).into();
                let theirs = cranelift_codegen::incremental_cache::compute_cache_key(&*isa, &f);
                assert_eq!(format!("CacheKeyHash:{ours:?}"), theirs.to_string());
            }
        }
    }

    /// A function with numbers of every size in its IR: constants, a slot, a load, a branch.
    fn full_fn() -> cranelift_codegen::ir::Function {
        use cranelift_codegen::ir::{
            types, AbiParam, Function, InstBuilder, MemFlags, Signature, StackSlotData,
            StackSlotKind, UserFuncName,
        };
        use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
        let mut sig = Signature::new(cranelift_codegen::isa::CallConv::SystemV);
        sig.params.push(AbiParam::new(types::I64));
        sig.returns.push(AbiParam::new(types::I64));
        let mut f = Function::with_name_signature(UserFuncName::user(0, 7), sig);
        let mut ctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut f, &mut ctx);
        let (entry, then, last) = (b.create_block(), b.create_block(), b.create_block());
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let slot =
            b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 24, 3));
        let p = b.block_params(entry)[0];
        let big = b.ins().iconst(types::I64, 0x0123_4567_89ab_cdef);
        let float = b.ins().f64const(-2.5);
        let small = b.ins().iconst(types::I8, 3);
        b.ins().stack_store(small, slot, 5);
        b.ins().stack_store(float, slot, 8);
        let read = b.ins().load(types::I64, MemFlags::trusted(), p, -40);
        let sum = b.ins().iadd(read, big);
        b.ins().brif(sum, then, &[], last, &[]);
        b.switch_to_block(then);
        b.ins().jump(last, &[]);
        b.switch_to_block(last);
        b.ins().return_(&[sum]);
        b.seal_all_blocks();
        b.finalize();
        f
    }

    /// The flags and the CPU's features are in the key: code built for other settings is a miss.
    #[test]
    fn other_flags_or_cpu_features_give_another_key() {
        let f = empty_fn();
        let plain = function_key(&*isa(false, None), &f);
        assert_eq!(plain, function_key(&*isa(false, None), &f));
        assert_ne!(plain, function_key(&*isa(true, None), &f), "opt_level");
        assert_ne!(
            plain,
            function_key(&*isa(false, Some("x86-64-v3")), &f),
            "CPU features"
        );
    }

    /// `CRANELIFT` names the Cranelift the workspace builds with.
    #[test]
    fn the_version_is_the_locked_one() {
        let lock = include_str!("../../../Cargo.lock");
        let at = lock.find("name = \"cranelift-codegen\"\n").unwrap();
        let version = lock[at..].lines().nth(1).unwrap();
        let version = version.trim_start_matches("version = ").trim_matches('"');
        assert_eq!(CRANELIFT, format!("cranelift-codegen {version}"));
    }
}
