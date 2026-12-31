//! Which std functions the cache serves, and what each one's code may inline.
//!
//! Served: every function defined in std (generic, caller-tracking and frozen instances too)
//! except
//! - in a release build, small ones ([`SMALL`]) and those std marks `@inline`, which stay where
//!   callers can inline them; a debug build inlines neither, so it links them too, and keeps only
//!   the helpers its optimizer level inlines ([`Rule::Debug`]);
//! - in a release build by default ([`Rule::NoInline`]), every function std does not mark
//!   `@noInline`: the optimizer may inline or specialize any other into its callers, so only a
//!   function it never inlines runs the same from an object;
//! - renamed duplicates (`$dup`), which are not the same function in every program;
//! - those whose inlinable set ([`inlinable`]) reaches a static with identity (relocations, or
//!   written: vtables, type descriptors, module state) that can't be named: such statics are
//!   named and used by address from the program (`statics`), unless another static has the same
//!   contents;
//! - in a release build, those whose inlinable set calls through a function pointer: in the
//!   program `const_fields` specializes them for the closure their caller passes and inlines it
//!   (`Array.map`, `Map.upsert` ran 3-6% slower compiled on their own). A debug build specializes
//!   nothing;
//! - in a debug build, those whose inlinable set shows a place in the program's own files
//!   ([`user_sites`]): a caller-tracking instance per call site. Its key holds that path, so no
//!   other program can link it, while Cranelift, whose key leaves data out, shares its code with
//!   every program that has the instance;
//! - in a release build by default, those the optimizer would clone for a function gated on a CPU
//!   extension (`velt_opt`'s `gated_clones`), and gated ones whose code calls such a function
//!   without compiling it: in the program the clone has the extension's check folded away, which
//!   their object, compiled without it, would not ([`simd_checking`]);
//! - in a release build, those [`NEVER_SERVED`] names, whose callers pass them constants the
//!   program folds into them.
//!
//! What a served function's object is compiled with ([`Depth`]): the small functions it calls
//! (and those marked `@inline`), or in a release build by default every function it reaches
//! through functions not marked `@noInline`, as copies of its own.

use std::collections::{BTreeMap, HashSet};

use velt_vir::vir::{self, Callee, Const, Inline, Linkage, Operand, Rvalue, Stmt, Terminator};

use super::statics::{self, Names};

/// Functions of fewer statements (terminators included) than this stay in the program, where
/// they can be inlined (velt_opt's `SMALL_COST` is 40).
pub(super) const SMALL: usize = 40;

/// Which std functions stay in the program for its callers' sake.
#[derive(Clone, Copy)]
pub(super) enum Rule<'a> {
    /// Those its optimizer may inline ([`inlines`]).
    Release,
    /// A release build's default: as [`Rule::Release`], and every function std does not mark
    /// `@noInline` (`Inline::Never`). Those are never inlined into a caller, so serving their
    /// objects changes no caller's code, and their callers' clang no longer compiles them.
    /// `simd`: [`simd_checking`] of the program.
    NoInline { simd: &'a [bool] },
    /// A debug build: those `velt_opt::debug_inlined` marks. Calls of the others stay calls in
    /// its code, so what serves them can only make it faster. `thread_data`: the program's
    /// thread-local values are data that an object can share
    /// (`velt_codegen_cl::has_thread_local_data`); else code reaching one stays in the program too.
    /// `user_sites`: [`user_sites`] of the program.
    Debug {
        helpers: &'a [bool],
        thread_data: bool,
        user_sites: &'a [bool],
    },
}

/// Which of the functions a served function calls its object is compiled with (their bodies,
/// which the optimizers may inline into it, and which are in its key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Depth {
    /// The small ones and those std marks `@inline`, which an optimized caller inlines whatever
    /// else it knows; the object keeps them as declarations with their bodies, and calls the
    /// program's copy where it doesn't inline one.
    Small,
    /// Every function it reaches through functions not marked `@noInline`, whatever their size,
    /// as copies of its own (`compile::own_copies`): in the program velt_opt and LLVM inline
    /// large callees into it too. With the small ones alone, `f64Text`'s object called
    /// `floatText`, and `bench/stdport/float_to_string` ran 5.2% slower.
    Whole,
}

/// Whether a function compiled at `depth` has `f`'s body compiled into it (its callers' keys
/// hold it): small or marked `@inline` (any function at [`Depth::Whole`]), and not marked
/// `@noInline`: such a function stays a call, so its callers' objects declare it.
pub(super) fn inlines(f: &vir::Function, depth: Depth) -> bool {
    let compiled_in = match depth {
        // (Of one still put away `unpack_named` saw that it is not.)
        Depth::Small => f.inline == Inline::Always || (!f.is_packed() && size(f) < SMALL),
        Depth::Whole => true,
    };
    f.inline != Inline::Never && compiled_in
}

impl Rule<'_> {
    /// A release build's rule: the optimizer inlines and specializes across functions.
    fn release(self) -> bool {
        matches!(self, Rule::Release | Rule::NoInline { .. })
    }

    /// What a served function's object is compiled with under this rule.
    pub fn depth(self) -> Depth {
        match self {
            Rule::NoInline { .. } => Depth::Whole,
            Rule::Release | Rule::Debug { .. } => Depth::Small,
        }
    }
}

/// `f`'s statements, terminators included.
pub(super) fn size(f: &vir::Function) -> usize {
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
}

/// Where the source map holds what std's generators wrote for a program (veltc's
/// `generate::GENERATED_DIR`, then the generator's std path).
const GENERATED_STD: &str = "<generated>/std/";

/// Whether `f` is std's code: defined in std, or written for this program by one of std's
/// generators (`JSON.parse<T>`'s reader of `T`). Generated code is served like a generic
/// instance: its key is its code, so a program that generates the same code links it.
fn is_std(f: &vir::Function) -> bool {
    is_std_name(&velt_vir::mangle::demangle(&f.symbol))
}

/// [`is_std`] of a demangled name.
fn is_std_name(name: &str) -> bool {
    velt_common::std_modules::is_std(name) || name.starts_with(GENERATED_STD)
}

/// Whether [`NEVER_SERVED`] names `f`.
fn never_served(f: &vir::Function) -> bool {
    NEVER_SERVED.contains(&velt_vir::mangle::demangle(&f.symbol).as_str())
}

/// The std functions a release build never serves, by name (`<std module>::<function>`, a function
/// that is neither generic nor a method: the name is matched whole): each stays in the program,
/// compiled with it, whatever it is marked. Debug builds, which fold no constants, still serve
/// them. For a `@noInline` function whose
/// callers, inlined into the program's code, pass it constants: in the program LLVM specializes
/// it for them, an object compiled once can't. A tool std's authors use deliberately, each entry
/// with why (design/std-object.md "Never served"); a name that no longer exists in std fails a
/// test.
pub(super) const NEVER_SERVED: &[&str] = &[
    // `toFixed` (std/lang/number/to_fixed) is inlined into its callers and passes their `digits`,
    // a constant at most call sites (`toFixed(2)`): the power of ten and the point's place fold.
    // Served, `bench/stdport/to_fixed` ran 3.1 % more instructions.
    "std/lang/number/fixed::fixedText",
    // `charCodeAt` stepping from a unit it read before (std/lang/string/positions): velt_opt's
    // `char_cursor` calls it in loops and has the backend inline it there (#4099). Served, the
    // calls stay calls of an object compiled for the one caller it had before that pass, which
    // passes "nothing to step from": `bench/strings_utf16/char_code_at` ran 2.15 times the
    // instructions.
    "std/lang/string/positions::charCodeAtFrom",
];

/// Whether `program` has a std function marked `@noInline` that [`Rule::NoInline`] may serve,
/// by the marker alone: without one, a release build looks no further.
pub(super) fn has_no_inline(program: &vir::Program) -> bool {
    (program.funcs.iter()).any(|f| {
        f.inline == Inline::Never
            && f.linkage == Linkage::Internal
            && !f.blocks.is_empty()
            && is_std(f)
            && !never_served(f)
    })
}

/// The functions of `program` the cache serves (`names`: its statics' names).
pub(super) fn candidates(program: &vir::Program, names: &Names, rule: Rule) -> Vec<usize> {
    (0..program.funcs.len())
        .filter(|&i| reason(program, names, rule, i).is_none())
        .collect()
}

/// Whether the cache serves function `i` of `program`.
pub(super) fn serves(program: &vir::Program, names: &Names, rule: Rule, i: usize) -> bool {
    reason(program, names, rule, i).is_none()
}

/// The functions of `program` whose symbols are among `made`.
pub(super) fn named(program: &vir::Program, made: &HashSet<String>) -> Vec<usize> {
    (0..program.funcs.len())
        .filter(|&i| made.contains(&program.funcs[i].symbol))
        .collect()
}

/// Takes the bodies out that serving the functions `made` names reads, where they were put away: theirs,
/// and those compiled into them at `depth` ([`inlinable`]). A large program has some hundred of its
/// functions there and the others stay as they are.
pub(super) fn unpack_named(program: &mut vir::Program, made: &HashSet<String>, depth: Depth) {
    let mut out = named(program, made);
    let mut seen: HashSet<usize> = out.iter().copied().collect();
    while let Some(i) = out.pop() {
        program.funcs[i].unpack();
        for c in referenced(&program.funcs[i]) {
            if !seen.insert(c) {
                continue;
            }
            let f = &program.funcs[c];
            let compiled_in = match f.is_packed() {
                true => inlines(&f.whole(), depth),
                false => inlines(f, depth),
            };
            if compiled_in {
                out.push(c);
            }
        }
    }
}

/// Why std function `i` stays in the program; `None` when the cache serves it.
fn reason(program: &vir::Program, names: &Names, rule: Rule, i: usize) -> Option<&'static str> {
    let f = &program.funcs[i];
    if f.linkage != Linkage::Internal || !f.has_body() {
        return Some("not internal");
    }
    let name = velt_vir::mangle::demangle(&f.symbol);
    if !is_std_name(&name) {
        return Some("not internal");
    }
    if rule.release() && NEVER_SERVED.contains(&name.as_str()) {
        return Some("never served");
    }
    match rule {
        Rule::NoInline { .. } if f.inline != Inline::Never => return Some("inlinable"),
        Rule::Release if inlines(f, Depth::Small) => return Some("small"),
        Rule::Debug { helpers, .. } if helpers.get(i) == Some(&true) => return Some("small"),
        _ => {}
    }
    if f.symbol.contains("$dup") {
        return Some("$dup");
    }
    if f.baseline {
        return Some("the start-up check");
    }
    let set = inlinable(program, i, rule.depth());
    if matches!(
        rule,
        Rule::Debug {
            thread_data: false,
            ..
        }
    ) && set.iter().any(|&j| reaches_thread_local(program, j))
    {
        return Some("thread-local values");
    }
    let reached = statics::reached(program, &set);
    if let Rule::Debug { user_sites, .. } = rule {
        if reached.iter().any(|&s| user_sites.get(s) == Some(&true)) {
            return Some("call sites in the program");
        }
    }
    if !statics::nameable(names, &reached) {
        return Some("statics with identity");
    }
    if rule.release()
        && set
            .iter()
            .any(|&j| calls_through_pointer(&program.funcs[j]))
    {
        return Some("callbacks");
    }
    if let Rule::NoInline { simd } = rule {
        let checks = |j: usize| simd.get(j) == Some(&true);
        let gated = set.iter().any(|&j| !program.funcs[j].target.is_empty());
        if checks(i) || (gated && declared(program, &set).into_iter().any(checks)) {
            return Some("SIMD dispatch");
        }
    }
    None
}

/// Per function of `program`, whether `velt_opt`'s `gated_clones` may clone it for a function
/// gated on a CPU extension: an ordinary function (no target of its own, not a poll function)
/// that checks a CPU extension (`velt_simd_has_<ext>`), itself or through functions it
/// references.
pub(super) fn simd_checking(program: &vir::Program) -> Vec<bool> {
    let ordinary = |f: &vir::Function| f.target.is_empty() && !f.is_poll;
    let checks_itself = |f: &vir::Function| {
        (f.blocks.iter()).any(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Extern(e),
                ..
            } => matches!(
                velt_vir::simd::SimdCall::of_symbol(&program.ext(*e).symbol),
                Some(velt_vir::simd::SimdCall::Has(_))
            ),
            _ => false,
        })
    };
    let mut checks: Vec<bool> = (program.funcs.iter())
        .map(|f| ordinary(f) && checks_itself(f))
        .collect();
    let mut callers: Vec<Vec<usize>> = vec![vec![]; program.funcs.len()];
    for (i, f) in program.funcs.iter().enumerate() {
        for c in referenced(f) {
            callers[c].push(i);
        }
    }
    let mut pending: Vec<usize> = (0..checks.len()).filter(|&i| checks[i]).collect();
    while let Some(c) = pending.pop() {
        for &i in &callers[c] {
            if !checks[i] && ordinary(&program.funcs[i]) {
                checks[i] = true;
                pending.push(i);
            }
        }
    }
    checks
}

/// Per static of `program`, whether it is a location outside std, as a caller-tracking instance
/// reports it. Std's files show as `std/<path>`, and what its generators wrote as
/// `<generated>/std/<path>`. By the text alone: `Program::files` is empty where a build keeps no
/// line information, as a debug build linked by MSVC's linker does.
pub(super) fn user_sites(program: &vir::Program) -> Vec<bool> {
    (program.statics.iter())
        .map(|s| {
            site_path(&s.bytes)
                .is_some_and(|path| !path.starts_with("std/") && !path.starts_with(GENERATED_STD))
        })
        .collect()
}

/// The path of a location's text, ` at <path>:<line>:<col>`. The path may hold colons of its own
/// (`C:/app.velt`), so the numbers are read from the end.
fn site_path(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?.strip_prefix(" at ")?;
    let (text, col) = text.rsplit_once(':')?;
    let (path, line) = text.rsplit_once(':')?;
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (number(line) && number(col)).then_some(path)
}

/// The std code of `program` by why it stays in the program (statements), and how much the
/// cache serves (`VELT_STD_OBJECT_STATS`).
pub(super) fn reasons(
    program: &vir::Program,
    names: &Names,
    rule: Rule,
) -> BTreeMap<&'static str, usize> {
    let mut by = BTreeMap::new();
    for (i, f) in program.funcs.iter().enumerate() {
        if is_std(f) {
            *by.entry(reason(program, names, rule, i).unwrap_or("served"))
                .or_default() += size(f);
        }
    }
    by
}

/// Function `i` and every function compiled into it at `depth` ([`inlines`]) that it reaches
/// through such functions: what its code compiled on its own may inline. In a deterministic
/// order, `i` first.
pub(super) fn inlinable(program: &vir::Program, i: usize, depth: Depth) -> Vec<usize> {
    let mut seen = HashSet::from([i]);
    let mut order = vec![i];
    let mut n = 0;
    while let Some(&j) = order.get(n) {
        n += 1;
        for c in referenced(&program.funcs[j]) {
            let f = &program.funcs[c];
            if f.linkage == Linkage::Internal && inlines(f, depth) && seen.insert(c) {
                order.push(c);
            }
        }
    }
    order
}

/// The functions the code of `set` (an [`inlinable`] set) calls without compiling them, and those
/// the statics it reaches name (it may load and call them): what its object declares, in a
/// deterministic order.
pub(super) fn declared(program: &vir::Program, set: &[usize]) -> Vec<usize> {
    let mut seen: HashSet<usize> = set.iter().copied().collect();
    let mut out = vec![];
    let named = statics::functions(program, &statics::reached(program, set));
    let called = set.iter().flat_map(|&j| referenced(&program.funcs[j]));
    let hooks = heap_hooks(program, set);
    for c in called.chain(named).chain(hooks) {
        if seen.insert(c) {
            out.push(c);
        }
    }
    out
}

/// The calls velt_opt's `heap_calls` makes calls of std's hooks, in a program lowered with them
/// (its `HOOKS`): the runtime allocator's externs, and std's `endProcess`, which a build with the
/// checking allocator has call `heapExit` (its `exit_pair`).
const HEAP_HOOKS: [(&str, &str); 4] = [
    ("velt_heap_alloc", velt_common::std_hook!(heap_alloc)),
    ("velt_heap_realloc", velt_common::std_hook!(heap_realloc)),
    ("velt_heap_free", velt_common::std_hook!(heap_free)),
    (
        velt_common::std_hook!(process_exit),
        velt_common::std_hook!(heap_exit),
    ),
];

/// std's heap hooks whose calls ([`HEAP_HOOKS`]) the code of `set` makes, where the program has
/// them: the object's optimizer makes those calls the hooks' (`heap_calls`), which it declares, so
/// that its blocks come from the program's allocator, as the program's own do. A runtime call
/// instead would not link.
pub(super) fn heap_hooks(program: &vir::Program, set: &[usize]) -> Vec<usize> {
    static EXIT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let exit = EXIT.get_or_init(|| velt_vir::mangle::mangle(HEAP_HOOKS[3].0));
    let mut called = [false; 4];
    for b in set.iter().flat_map(|&j| &program.funcs[j].blocks) {
        match &b.term {
            Terminator::Call {
                callee: Callee::Extern(e),
                ..
            } => {
                let symbol = program.ext(*e).symbol.as_str();
                if let Some(k) = HEAP_HOOKS[..3].iter().position(|(s, _)| *s == symbol) {
                    called[k] = true;
                }
            }
            Terminator::Call {
                callee: Callee::Func(f),
                ..
            } if program.funcs[f.0 as usize].symbol == *exit => called[3] = true,
            _ => {}
        }
    }
    if !called.contains(&true) {
        return vec![];
    }
    let hooks = hook_functions(program);
    (0..4)
        .filter(|&k| called[k])
        .filter_map(|k| hooks[k])
        .collect()
}

/// The functions of `program` that are [`HEAP_HOOKS`]' hooks, found once per program: a build
/// asks for each std function it keys (thousands), and a look through every function each time
/// cost a debug build of a medium program 2.5% (veltc's own instructions).
fn hook_functions(program: &vir::Program) -> [Option<usize>; 4] {
    type Memo = Option<(usize, usize, [Option<usize>; 4])>;
    thread_local!(static MEMO: std::cell::Cell<Memo> = const { std::cell::Cell::new(None) });
    static SYMBOLS: std::sync::OnceLock<[String; 4]> = std::sync::OnceLock::new();
    let symbols = SYMBOLS.get_or_init(|| HEAP_HOOKS.map(|(_, h)| velt_vir::mangle::mangle(h)));
    // The memo holds for the program at this address with this many functions, and each hook
    // found is checked by its symbol (a program is never changed into another in place).
    let at = program as *const vir::Program as usize;
    let n = program.funcs.len();
    let still = |found: &[Option<usize>; 4]| {
        (found.iter().zip(symbols)).all(|(f, s)| f.is_none_or(|i| program.funcs[i].symbol == *s))
    };
    if let Some((a, len, found)) = MEMO.get() {
        if a == at && len == n && still(&found) {
            return found;
        }
    }
    let mut found = [None; 4];
    for (i, f) in program.funcs.iter().enumerate() {
        if let Some(k) = symbols.iter().position(|s| *s == f.symbol) {
            found[k] = Some(i);
        }
    }
    MEMO.set(Some((at, n, found)));
    found
}

/// Whether function `j` reads or writes a thread-local value.
fn reaches_thread_local(program: &vir::Program, j: usize) -> bool {
    (program.funcs[j].blocks.iter()).any(|b| match &b.term {
        Terminator::Call {
            callee: Callee::Extern(e),
            ..
        } => velt_vir::tls::TlsCall::of_symbol(&program.ext(*e).symbol).is_some(),
        _ => false,
    })
}

/// Whether `f` calls through a function pointer.
fn calls_through_pointer(f: &vir::Function) -> bool {
    (f.blocks.iter()).any(|b| {
        matches!(
            &b.term,
            Terminator::Call {
                callee: Callee::Ptr(_),
                ..
            }
        )
    })
}

/// The functions `f` calls or takes the address of.
pub(super) fn referenced(f: &vir::Function) -> Vec<usize> {
    let mut out = vec![];
    visit(f, &mut |op| {
        if let Operand::Const(Const::Func(id), _) = op {
            out.push(id.0 as usize);
        }
    });
    for b in &f.blocks {
        if let Terminator::Call {
            callee: Callee::Func(id),
            ..
        } = &b.term
        {
            out.push(id.0 as usize);
        }
    }
    out
}

/// Every operand of `f`'s code.
pub(super) fn visit(f: &vir::Function, each: &mut dyn FnMut(&Operand)) {
    for b in &f.blocks {
        for s in &b.stmts {
            match s {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => each(a),
                    Rvalue::Binary(_, a, c) => {
                        each(a);
                        each(c);
                    }
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        ops.iter().for_each(&mut *each)
                    }
                    Rvalue::AddrOf(_) => {}
                },
                Stmt::MemCopy { dst, src, .. } => {
                    each(dst);
                    each(src);
                }
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    each(dst);
                    each(src);
                    each(len);
                }
                Stmt::MemSet { dst, byte, len } => {
                    each(dst);
                    each(byte);
                    each(len);
                }
                Stmt::Nop => {}
            }
        }
        match &b.term {
            Terminator::Branch { cond, .. } => each(cond),
            Terminator::Switch { value, .. } => each(value),
            Terminator::Return(op) => each(op),
            Terminator::Call { callee, args, .. } => {
                if let Callee::Ptr(through) = callee {
                    each(&through.target);
                }
                args.iter().for_each(&mut *each);
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
