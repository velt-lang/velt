//! A release build's default use of the std cache: the std functions marked `@noInline` link
//! objects compiled once, optimized as a release build optimizes them, and everything else goes on
//! as in any release build.
//!
//! The optimizer never inlines a `@noInline` function into a caller, so its object holds the code
//! the program would have compiled for it, and the program's clang no longer compiles it. Every
//! other std function stays in the program, where it can be inlined and specialized
//! (`select::Rule::NoInline`). The object is compiled with copies of its own of every function it
//! reaches through functions not marked `@noInline` (`select::Depth::Whole`, all in its key), so
//! velt_opt and LLVM optimize it with the callees the program would optimize it with; only the
//! `@noInline` functions it calls, and those whose address it takes, are the program's. What it
//! can't see is its callers' arguments (constants the program could fold into it).
//!
//! As in a debug build (`serve`), a function whose key is in the cache is served, its object placed
//! before the program is optimized; a miss stays in the program, and no clang starts for it. Only
//! `velt cache warm` stores release objects (`VELT_STD_OBJECT_FILL`). Unlike a debug build's, a
//! served function stays in the program while velt_opt optimizes it, and becomes a declaration
//! after ([`Served::take_out`]): it is never inlined, but what it spends of the inliner's budget,
//! inlining its callees into itself, and the room it takes in that budget, would otherwise go to
//! the rest of the program, which would be inlined differently for it (`bench/stdport/brotli_stream_*`
//! +3.5 to +6.6 % with it taken out before). So the program's code is the same as without the
//! cache, but for the functions made visible to the objects. The optimizer leaves the served bodies
//! to the inliner (`velt_opt::optimize_served`): no per-function pass works on code that is dropped.
//! A served function has two keys ([`Keys`]): with the program's parameter attributes, and without
//! those that depend on the whole program, under which an object right in any program is stored.
//! The functions its object calls are made visible to it (`Export`) before, so that the optimizer
//! takes no facts about them from the program's calls. Then the program links the objects of what
//! it still calls ([`Served::linked`]), as [`super::link`] does. The keys are [`super::split`]'s:
//! the CPU the program is built for, clang, and a release build's code, so a debug build's object
//! never serves a release build.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use velt_build_cache::{Cache, Key};
use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{self, Linkage};

use super::key::Assumed;
use super::{carried, compile, declare, expose, key, prebuilt_pair, select, serve, statics, stats};
use super::{Place, KIND};
use crate::driver::BuildOptions;

/// What a release build's objects are compiled with: copies of their own of every function they
/// reach through functions not marked `@noInline` (`select::Depth::Whole`).
const DEPTH: select::Depth = select::Depth::Whole;

/// What [`serve`] serves: per function, its symbol, the other functions served that its object
/// may call, and its object in place. [`Served::take_out`] takes them out once the program is
/// optimized.
#[derive(Default)]
pub(in crate::driver) struct Served {
    entries: Vec<(String, Vec<String>, PathBuf)>,
    /// What is known of the functions, by symbol (`vir::Function::object_facts`).
    facts: HashMap<String, vir::ObjectFacts>,
}

impl Served {
    /// The symbols of the functions served, which the optimizer leaves to the inliner
    /// (`velt_opt::optimize_served`): their bodies are dropped once it is done.
    pub fn symbols(&self) -> HashSet<String> {
        (self.entries.iter()).map(|(s, _, _)| s.clone()).collect()
    }
}

/// Where a release build looks for the functions' objects.
pub(in crate::driver) enum Store {
    /// The build cache (`VELT_STD_OBJECT=noinline`).
    Cache(&'static Cache),
    /// What the toolchain carries.
    Toolchain(carried::Carried),
    /// This directory, into which the build compiles what it lacks, for a toolchain to carry. It links
    /// none of them.
    Collect(PathBuf),
}

impl Store {
    /// The store of a release build of `program` with `opts`, from the build cache (`cached`) or as every
    /// release build; `None` where it can have no function of the program: without one marked `@noInline`, a
    /// build does nothing it would not do without the objects. The toolchain's are for the target's default
    /// CPU alone.
    pub fn of(program: &vir::Program, opts: &BuildOptions, cached: bool) -> Option<Store> {
        if !select::has_no_inline(program) {
            return None;
        }
        if cached {
            let cache = crate::build_cache::cache()?;
            return (cache.has_files(KIND) || serve::fill()).then_some(Store::Cache(cache));
        }
        if opts.cpu.is_some() {
            return None;
        }
        match carried::collecting() {
            Some(dir) => Some(Store::Collect(dir)),
            None => carried::Carried::of_toolchain(&opts.target()).map(Store::Toolchain),
        }
    }

    fn inputs(&self, opts: &BuildOptions, cg: &velt_codegen_cl::CodegenOptions) -> key::Inputs {
        match self {
            Store::Cache(_) => key::Inputs::of(opts, cg),
            Store::Toolchain(_) | Store::Collect(_) => {
                let heap = crate::driver::heap_hooks::prebuilt_heap(&cg.target);
                let line = super::shipped::compiler_line(crate::driver::debug_runtime(), heap);
                key::Inputs::carried(&cg.target, &line)
            }
        }
    }
}

/// An object found.
enum Object {
    File(PathBuf),
    Bytes(compile::WithFacts),
}

/// Serve the `@noInline` std functions the cache holds (lowered, not optimized),
/// placing their objects in `place`; with `VELT_STD_OBJECT_FILL`, compile the others for `cg`
/// and store them first.
pub(in crate::driver) fn serve(
    program: &mut vir::Program,
    opts: &BuildOptions,
    cg: &velt_codegen_cl::CodegenOptions,
    place: &Place,
    store: &Store,
) -> Served {
    let simd = select::simd_checking(program);
    let rule = select::Rule::NoInline { simd: &simd };
    let canon = Canon::new(program, Mode::Link);
    let names = statics::Names::new(program, &canon);
    if stats() {
        eprintln!(
            "velt: std cache: std statements by reason: {:?}",
            select::reasons(program, &names, rule)
        );
    }
    let inputs = store.inputs(opts, cg);
    let mut found: Vec<(usize, Object)> = vec![];
    let mut missing: Vec<(usize, Keys)> = vec![];
    let mut conservative = 0;
    let mut memo = HashMap::new();
    let filling = matches!(store, Store::Cache(_)) && serve::fill();
    for i in select::candidates(program, &names, rule) {
        let keys = Keys::of(program, &canon, &inputs, i, &mut memo);
        match keys.linked(store, filling) {
            Some((object, assumed)) => {
                conservative += usize::from(assumed == Assumed::Conservative);
                found.push((i, object));
            }
            None => missing.push((i, keys)),
        }
    }
    drop(canon);
    let misses = missing.len();
    let mut compiled = 0;
    match store {
        Store::Cache(cache) if filling => {
            let stored = fill(program, &names, cg, cache, missing);
            compiled = stored.len();
            found.extend(stored.into_iter().map(|(i, path)| (i, Object::File(path))));
        }
        Store::Collect(dir) => collect(program, &names, cg, dir, &missing),
        _ => {}
    }
    let catches = super::prebuilt_pair::catches(program);
    place.clear();
    let mut placed: Vec<(usize, PathBuf)> = vec![];
    let mut served = Served::default();
    for (i, object) in found {
        let n = placed.len();
        let object = match object {
            Object::File(path) => place.put(n, &path, catches).ok(),
            Object::Bytes((object, facts)) => {
                let symbol = || program.funcs[i].symbol.clone();
                served.facts.extend(facts.map(|f| (symbol(), f)));
                prebuilt_pair::put_bytes(place, &n.to_string(), &object, catches)
            }
        };
        if let Some(object) = object {
            placed.push((i, object));
        }
    }
    placed.sort_unstable_by_key(|&(i, _)| i);
    let taken: HashSet<usize> = placed.iter().map(|&(i, _)| i).collect();
    // Every set as keyed, before anything is exported: `inlinable` follows internal functions
    // only, and exporting one would hide it from the sets after.
    let linked: Vec<(usize, Vec<usize>)> = (placed.iter())
        .map(|&(i, _)| (i, select::inlinable(program, i, DEPTH)))
        .collect();
    for ((i, object), (_, set)) in placed.into_iter().zip(&linked) {
        let calls = super::served_callees(program, i, set, &taken);
        let symbol = program.funcs[i].symbol.clone();
        served.entries.push((symbol, calls, object));
    }
    for (_, set) in &linked {
        let reached = statics::reached(program, set);
        statics::export(program, &names, &reached);
    }
    expose(program, &linked, DEPTH);
    if stats() {
        eprintln!(
            "velt: std cache: {} found, {compiled} compiled, {} left in the program",
            linked.len().saturating_sub(compiled),
            misses - compiled
        );
        if conservative > 0 {
            eprintln!("velt: std cache: {conservative} found without whole-program attributes");
        }
    }
    served
}

/// A function's two keys ([`Assumed`]): with the program's parameter attributes, and without
/// those that depend on the whole program. The same key when it has none of those.
#[derive(Clone, Copy)]
struct Keys {
    program: Key,
    conservative: Key,
}

impl Keys {
    fn of(
        program: &vir::Program,
        canon: &Canon,
        inputs: &key::Inputs,
        i: usize,
        memo: &mut HashMap<usize, String>,
    ) -> Keys {
        let mut at = |assumed| super::release_key(program, canon, inputs, i, DEPTH, assumed, memo);
        Keys {
            program: at(Assumed::Program),
            conservative: at(Assumed::Conservative),
        }
    }

    /// The object to link and what it assumes: the one compiled with this program's attributes,
    /// else the one compiled without the whole-program ones, which is right in any program.
    fn find(&self, cache: &Cache) -> Option<(PathBuf, Assumed)> {
        let at = |key, assumed| cache.path_of(KIND, key).map(|p| (p, assumed));
        at(&self.program, Assumed::Program)
            .or_else(|| at(&self.conservative, Assumed::Conservative))
    }

    /// The object of `cache` this build links, if it links one it doesn't compile: [`Keys::find`]'s, but
    /// none for the one without the whole-program attributes in a filling build, which compiles
    /// and stores its own for programs like it.
    fn cached(&self, cache: &Cache, filling: bool) -> Option<(PathBuf, Assumed)> {
        match self.find(cache)? {
            (_, Assumed::Conservative) if filling => None,
            found => Some(found),
        }
    }

    /// The object of `store` this build links, if it links one it doesn't compile.
    fn linked(&self, store: &Store, filling: bool) -> Option<(Object, Assumed)> {
        match store {
            Store::Cache(cache) => {
                let (path, assumed) = self.cached(cache, filling)?;
                Some((Object::File(path), assumed))
            }
            Store::Toolchain(carried) => {
                let at = |key, assumed| {
                    let found = carried.object(carried.find(key)?)?;
                    Some((Object::Bytes(found), assumed))
                };
                at(&self.program, Assumed::Program)
                    .or_else(|| at(&self.conservative, Assumed::Conservative))
            }
            Store::Collect(_) => None,
        }
    }
}

/// `VELT_STD_OBJECT_FILL`: compile and store each of `missing` with this program's attributes,
/// which this build links, and, where those differ and the cache lacks it, also without the
/// whole-program ones, which a program with other attributes then finds. Where the object this
/// build links is, for each it has one of: its own, else the one without (stored before, or now).
fn fill(
    program: &vir::Program,
    names: &statics::Names,
    cg: &velt_codegen_cl::CodegenOptions,
    cache: &Cache,
    missing: Vec<(usize, Keys)>,
) -> Vec<(usize, PathBuf)> {
    let (each, stored_before) = to_compile(cache, missing);
    let mut stored = serve::compile_missing(program, names, cg, cache, each, DEPTH, true);
    // A function's own first (stored in the order given), then the one without.
    stored.extend(stored_before);
    stored.sort_by_key(|(i, _)| *i);
    stored.dedup_by_key(|(i, _)| *i);
    stored
}

/// Compile each of `missing` into `dir`, for a toolchain to carry, with this program's attributes and, where
/// those differ, without the whole-program ones. What fails is said: the toolchain would lack it.
fn collect(
    program: &vir::Program,
    names: &statics::Names,
    cg: &velt_codegen_cl::CodegenOptions,
    dir: &Path,
    missing: &[(usize, Keys)],
) {
    let mut each: ToCompile = vec![];
    for &(i, keys) in missing {
        each.push((i, keys.program, Assumed::Program));
        if keys.conservative != keys.program {
            each.push((i, keys.conservative, Assumed::Conservative));
        }
    }
    each.retain(|(_, key, _)| !carried::collected(dir, key));
    let programs = (each.iter())
        .map(|&(i, _, assumed)| compile::program_of(program, i, names, DEPTH, assumed))
        .collect();
    for ((i, key, _), object) in each.iter().zip(compile::each_with_facts(programs, cg)) {
        let stored = object.and_then(|o| carried::collect(dir, key, &o).map_err(|e| e.to_string()));
        if let Err(why) = stored {
            eprintln!(
                "velt: {} {}: {why}",
                carried::NOT_COLLECTED,
                program.funcs[*i].symbol
            );
        }
    }
}

/// Functions to compile and store: each one's index, the key it is stored under, and the
/// attributes its object is compiled with.
type ToCompile = Vec<(usize, Key, Assumed)>;

/// What [`fill`] compiles of `missing`, each key with the attributes its object is compiled with
/// (the key every other program looks up never with this program's), and, of those it doesn't
/// compile, where the cache has the object without the whole-program attributes.
fn to_compile(cache: &Cache, missing: Vec<(usize, Keys)>) -> (ToCompile, Vec<(usize, PathBuf)>) {
    let mut each = vec![];
    let mut stored_before = vec![];
    for (i, keys) in missing {
        each.push((i, keys.program, Assumed::Program));
        if keys.conservative == keys.program {
            continue;
        }
        match cache.path_of(KIND, &keys.conservative) {
            Some(path) => stored_before.push((i, path)),
            None => each.push((i, keys.conservative, Assumed::Conservative)),
        }
    }
    (each, stored_before)
}

impl Served {
    /// After `program` is optimized: each served function it still has a declaration, and the
    /// functions only they called removed (the optimizer kept them for them).
    pub fn take_out(&self, program: &mut vir::Program) {
        if self.entries.is_empty() {
            return;
        }
        let served: HashSet<&str> = (self.entries.iter()).map(|(s, _, _)| s.as_str()).collect();
        for f in &mut program.funcs {
            if served.contains(f.symbol.as_str()) && !f.blocks.is_empty() {
                declare(f);
                f.object_facts = self.facts.get(&f.symbol).cloned().map(Box::new);
            }
        }
        velt_opt::remove_unused_functions(program);
    }

    /// After `program` is optimized: the objects of the functions it still calls, closed over
    /// what those objects call. The others are removed from their place, as the optimizer dropped
    /// their declarations (it would have dropped the functions).
    pub fn linked(self, program: &vir::Program) -> Vec<PathBuf> {
        let calls: HashMap<&str, &[String]> = (self.entries.iter())
            .map(|(symbol, calls, _)| (symbol.as_str(), &calls[..]))
            .collect();
        let mut needed: HashSet<&str> = (program.funcs.iter())
            .filter(|f| f.linkage == Linkage::Import && calls.contains_key(f.symbol.as_str()))
            .map(|f| f.symbol.as_str())
            .collect();
        let mut pending: Vec<&str> = needed.iter().copied().collect();
        while let Some(s) = pending.pop() {
            for c in calls.get(s).copied().unwrap_or_default() {
                if needed.insert(c.as_str()) {
                    pending.push(c.as_str());
                }
            }
        }
        let mut objects = vec![];
        let mut dropped = 0;
        for (symbol, _, object) in &self.entries {
            match needed.contains(symbol.as_str()) {
                true => objects.push(object.clone()),
                false => {
                    let _ = std::fs::remove_file(object);
                    dropped += 1;
                }
            }
        }
        if stats() {
            eprintln!("velt: std cache: {dropped} no longer called");
        }
        objects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::std_cache::compile;

    /// After optimization, the objects linked are those of the functions still declared and of
    /// what their objects call; the others leave their place.
    #[test]
    fn only_what_is_still_called_is_linked() {
        let tmp = tempfile::tempdir().unwrap();
        let object = |name: &str| {
            let path = tmp.path().join(name);
            std::fs::write(&path, b"object").unwrap();
            path
        };
        let served = Served {
            entries: vec![
                ("a".into(), vec!["b".into()], object("0.o")),
                ("b".into(), vec![], object("1.o")),
                ("c".into(), vec![], object("2.o")),
            ],
            ..Served::default()
        };
        let declared =
            |s: &str| vir::Function::new(s.into(), vec![], vir::Ty::I64, Linkage::Import);
        let program = vir::Program {
            funcs: vec![declared("a"), declared("velt_test_other")],
            ..vir::Program::default()
        };
        let linked = served.linked(&program);
        assert_eq!(linked, [tmp.path().join("0.o"), tmp.path().join("1.o")]);
        assert!(!tmp.path().join("2.o").exists(), "no longer called");
    }

    /// `name(x)`: `stmts` times `x = x * 3`, then `x = f(x)` for each `f` of `calls` (by index).
    fn func(name: &str, stmts: usize, calls: &[usize], linkage: Linkage) -> vir::Function {
        use vir::{BasicBlock, BlockId, Callee, Const, FuncId, Local, Operand, Place, Rvalue};
        let mut f = vir::Function::new(name.into(), vec![vir::Ty::I64], vir::Ty::I64, linkage);
        let times3 = |_| {
            vir::Stmt::Assign(
                Place::local(Local(0)),
                Rvalue::Binary(
                    vir::BinOp::Mul,
                    Operand::Copy(Place::local(Local(0))),
                    Operand::Const(Const::int(3), vir::Ty::I64),
                ),
            )
        };
        let mut stmts: Vec<vir::Stmt> = (0..stmts).map(times3).collect();
        let mut blocks = vec![];
        for (n, &c) in calls.iter().enumerate() {
            blocks.push(BasicBlock {
                stmts: std::mem::take(&mut stmts),
                term: vir::Terminator::Call {
                    callee: Callee::Func(FuncId(c as u32)),
                    args: vec![Operand::Copy(Place::local(Local(0)))],
                    dest: Some(Place::local(Local(0))),
                    next: BlockId(n as u32 + 1),
                    unwind: None,
                },
            });
        }
        blocks.push(BasicBlock {
            stmts,
            term: vir::Terminator::Return(Operand::Copy(Place::local(Local(0)))),
        });
        f.blocks = blocks;
        f
    }

    /// Every function but the served one, as text.
    fn rest(program: &vir::Program) -> Vec<String> {
        (program.funcs.iter())
            .filter(|f| f.symbol != "served" && f.symbol != "only_served")
            .map(|f| format!("{} {:?} {:?}", f.symbol, f.linkage, f.blocks))
            .collect()
    }

    /// `x = 7` into a new local of `f` that nothing reads, in its entry block: what `dce` removes.
    fn dead_store(f: &mut vir::Function) {
        let dead = vir::Local(f.locals.len() as u32);
        f.locals.push(vir::LocalDecl::new(vir::Ty::I64, None));
        f.blocks[0].stmts.push(vir::Stmt::Assign(
            vir::Place::local(dead),
            vir::Rvalue::Use(vir::Operand::Const(vir::Const::int(7), vir::Ty::I64)),
        ));
    }

    /// Whether the function named `name` still has [`dead_store`]'s store, and how many calls.
    fn shape(p: &vir::Program, name: &str) -> (bool, usize) {
        let f = p.funcs.iter().find(|f| f.symbol == name).unwrap();
        let seven = vir::Rvalue::Use(vir::Operand::Const(vir::Const::int(7), vir::Ty::I64));
        let store = (f.blocks.iter().flat_map(|b| &b.stmts))
            .any(|s| matches!(s, vir::Stmt::Assign(_, rv) if *rv == seven));
        let calls = (f.blocks.iter())
            .filter(|b| matches!(b.term, vir::Terminator::Call { .. }))
            .count();
        (store, calls)
    }

    /// The program's code is the same with a function served as without (the brotli shape, #2607):
    /// `served` (`@noInline`) inlines `helper` 20 times, which spends the inliner's budget before
    /// `entry` inlines `small` at as many of its 100 calls as the budget lasts. Taken out before
    /// optimization, `served` spent nothing and took no room in the budget, and `entry` inlined
    /// `small` at other sites; taken out after, the rest is as without the cache, and what only
    /// `served` called is removed. Optimized as served (`velt_opt::optimize_served`, #2672), its body
    /// gets no per-function pass (its dead store stays until it is taken out), yet `helper` is still
    /// inlined into it, so the rest is the same again.
    #[test]
    fn a_function_taken_out_after_optimization_leaves_the_rest_as_without_the_cache() {
        let served_calls: Vec<usize> = [1; 20].into_iter().chain([4]).collect();
        let mut served_fn = func("served", 0, &served_calls, Linkage::Internal);
        served_fn.inline = vir::Inline::Never;
        dead_store(&mut served_fn);
        let entry_calls: Vec<usize> = std::iter::once(0).chain([2; 100]).collect();
        // Called by `served` alone and never inlined: in the program only for it. Last, so that
        // removing it renumbers nothing else.
        let mut only_served = func("only_served", 50, &[], Linkage::Internal);
        only_served.inline = vir::Inline::Never;
        let program = vir::Program {
            funcs: vec![
                served_fn,
                func("helper", 34, &[], Linkage::Internal),
                func("small", 34, &[], Linkage::Internal),
                func("entry", 0, &entry_calls, Linkage::Export),
                only_served,
            ],
            ..vir::Program::default()
        };
        let mut before = program.clone();
        declare(&mut before.funcs[0]);
        velt_opt::optimize(&mut before, velt_opt::OptLevel::Speed);
        let mut without = program.clone();
        velt_opt::optimize(&mut without, velt_opt::OptLevel::Speed);
        let served = Served {
            entries: vec![("served".into(), vec![], PathBuf::from("0.o"))],
            ..Served::default()
        };
        let mut skipped = program.clone();
        let mut with = program;
        velt_opt::optimize(&mut with, velt_opt::OptLevel::Speed);
        // `helper` inlined at its 20 sites: only `only_served` is still called.
        assert_eq!(shape(&with, "served"), (false, 1), "optimized");
        served.take_out(&mut with);
        let mut timings = velt_opt::PassTimings::new();
        let level = velt_opt::OptLevel::Speed;
        velt_opt::optimize_served(&mut skipped, level, &mut timings, &served.symbols());
        assert_eq!(
            shape(&skipped, "served"),
            (true, 1),
            "inlined into, no pass after"
        );
        served.take_out(&mut skipped);
        let calls = |p: &vir::Program| {
            let small = p.funcs.iter().position(|f| f.symbol == "small");
            let entry = p.funcs.iter().find(|f| f.symbol == "entry").unwrap();
            (entry.blocks.iter())
                .filter(|b| matches!(&b.term, vir::Terminator::Call { callee: vir::Callee::Func(c), .. } if Some(c.0 as usize) == small))
                .count()
        };
        // The budget limits the inlining: some of `small`'s sites are left.
        assert!((1..100).contains(&calls(&without)), "{}", calls(&without));
        assert_ne!(
            calls(&before),
            calls(&without),
            "taken out before, it moves the rest"
        );
        assert_eq!(calls(&with), calls(&without), "sites of `small` left");
        assert!(rest(&with) == rest(&without), "the rest's code differs");
        assert_eq!(
            calls(&skipped),
            calls(&without),
            "sites of `small` left, served skipped"
        );
        assert!(
            rest(&skipped) == rest(&without),
            "the rest's code differs, served skipped"
        );
        assert_eq!(skipped.funcs.len(), with.funcs.len());
        let declared = with.funcs.iter().find(|f| f.symbol == "served").unwrap();
        assert!(declared.blocks.is_empty() && declared.linkage == Linkage::Import);
        assert!(without.funcs.iter().any(|f| f.symbol == "only_served"));
        assert!(
            with.funcs.iter().all(|f| f.symbol != "only_served"),
            "what only it called is gone"
        );
    }

    /// `name(p)`, with `noalias readonly frozen` on `p` where `whole`: calls each of `calls` (by
    /// index) with `p`.
    fn assuming(name: &str, calls: &[usize], inline: vir::Inline, whole: bool) -> vir::Function {
        use vir::{BasicBlock, BlockId, Callee, Const, FuncId, Local, Operand, Place};
        let mut f = vir::Function::new(
            name.into(),
            vec![vir::Ty::Ptr],
            vir::Ty::I64,
            Linkage::Internal,
        );
        f.inline = inline;
        f.param_attrs = vec![vir::ParamAttrs {
            noalias: whole,
            readonly: whole,
            frozen: whole,
            nonnull: true,
            dereferenceable: 8,
        }];
        f.locals.push(vir::LocalDecl::new(vir::Ty::I64, None));
        let result = || Place::local(Local(1));
        f.blocks = (calls.iter().enumerate())
            .map(|(n, &c)| BasicBlock {
                stmts: vec![],
                term: vir::Terminator::Call {
                    callee: Callee::Func(FuncId(c as u32)),
                    args: vec![Operand::Copy(Place::local(Local(0)))],
                    dest: Some(result()),
                    next: BlockId(n as u32 + 1),
                    unwind: None,
                },
            })
            .collect();
        f.blocks.push(BasicBlock {
            stmts: vec![vir::Stmt::Assign(
                result(),
                vir::Rvalue::Use(Operand::Const(Const::int(0), vir::Ty::I64)),
            )],
            term: vir::Terminator::Return(Operand::Copy(result())),
        });
        f
    }

    /// `served`, its helper and `other` (`@noInline`), with `noalias readonly frozen` on their
    /// `p` where `whole`.
    fn with_attrs(whole: bool) -> vir::Program {
        vir::Program {
            funcs: vec![
                assuming("served", &[1, 2], vir::Inline::Never, whole),
                assuming("helper", &[], vir::Inline::Default, whole),
                assuming("other", &[], vir::Inline::Never, whole),
            ],
            ..vir::Program::default()
        }
    }

    /// The key every program looks up (without the whole-program attributes) only ever stores an
    /// object compiled without them. Here `served`, its own copy of `helper` and `other`,
    /// declared, have `noalias readonly frozen` on `p`; an object compiled with them may read
    /// `p`'s pointee once in a program where it changes during the call. A filling build that
    /// finds the object without them still compiles and stores its own, with this program's
    /// attributes, which programs like it then link.
    #[test]
    fn the_key_without_whole_program_attributes_stores_only_an_object_without_them() {
        let program = with_attrs(true);
        let canon = Canon::new(&program, Mode::Link);
        let names = statics::Names::new(&program, &canon);
        let inputs = key::Inputs {
            compiler: Key([1; 32]),
            backend: "clang a".into(),
            opt: "-O3".into(),
            target: "aarch64-apple-darwin".into(),
            cpu: None,
            release: true,
        };
        let keys_of = |p: &vir::Program| {
            let canon = Canon::new(p, Mode::Link);
            Keys::of(p, &canon, &inputs, 0, &mut HashMap::new())
        };
        let keys = keys_of(&program);
        assert_ne!(keys.program, keys.conservative);
        // A program where the three don't hold looks up this key, and its own is another.
        let other = keys_of(&with_attrs(false));
        assert_eq!(
            other.conservative, keys.conservative,
            "every program looks it up"
        );
        assert_eq!(other.program, other.conservative);
        assert_ne!(other.program, keys.program);
        let attrs = |assumed| {
            let alone = compile::program_of(&program, 0, &names, DEPTH, assumed);
            assert_eq!(alone.funcs.len(), 3, "served, its helper, other declared");
            (alone.funcs.iter())
                .flat_map(|f| &f.param_attrs)
                .map(|a| (a.noalias, a.readonly, a.frozen))
                .collect::<Vec<_>>()
        };
        assert_eq!(attrs(Assumed::Program), [(true, true, true); 3]);

        // An empty cache: both compiled, each with what its key says.
        let tmp = tempfile::tempdir().unwrap();
        let cache = Cache::new(tmp.path(), u64::MAX);
        assert!(keys.cached(&cache, true).is_none());
        let (each, stored_before) = to_compile(&cache, vec![(0, keys)]);
        assert!(stored_before.is_empty());
        assert_eq!(
            each,
            [
                (0, keys.program, Assumed::Program),
                (0, keys.conservative, Assumed::Conservative),
            ]
        );
        let (_, _, assumed) = each[1];
        let none = [(false, false, false); 3];
        assert_eq!(
            attrs(assumed),
            none,
            "on no function, under the key without"
        );

        // The one without found: a build that doesn't fill links it, one that fills compiles
        // and stores its own, and links the one found if its own fails to compile.
        let without = compile::store(&cache, &keys.conservative, b"object").unwrap();
        let found = keys.cached(&cache, false);
        assert_eq!(found, Some((without.clone(), Assumed::Conservative)));
        assert!(
            keys.cached(&cache, true).is_none(),
            "a filling build compiles"
        );
        let (each, stored_before) = to_compile(&cache, vec![(0, keys)]);
        assert_eq!(each, [(0, keys.program, Assumed::Program)]);
        assert_eq!(stored_before, [(0, without)]);

        // Its own stored too: every build links it.
        let own = compile::store(&cache, &keys.program, b"object").unwrap();
        for filling in [false, true] {
            assert_eq!(
                keys.cached(&cache, filling),
                Some((own.clone(), Assumed::Program))
            );
        }
    }
}
