//! A loop's `s.charCodeAt(i)` of text that is not ASCII steps from its last read instead of
//! translating `i`.
//!
//! Lowering reads a code unit of an ASCII string inline and calls std's `charCodeAtWide` for any
//! other (velt_vir `lower/strings.rs`): the Velt function, or its entry point in the build
//! cache's object of std/lang/string/positions.velt (`velt_vir::math::CHAR_CODE_AT_ENTRY`), which
//! installed toolchains ship. It translates `i` (`unitToByte`: the thread's last translation, a
//! breadcrumb table, a scan), about 120 instructions a character where a byte loop takes a few:
//! a URL parser's scans of text that is not ASCII ran 2.9 times the instructions of Rust's `url`
//! (#4099). std's `charCodeAtFrom(s, i, at, p)`, which the object exports too
//! ([`CHAR_CODE_AT_FROM_ENTRY`]), steps by one character from the position `p` of a unit `at` it
//! read before, when `i` is `at` or the unit after it, and returns the unit with its position.
//!
//! Here, after inlining, each call `d = charCodeAtWide(p, i)` in a loop whose string stays the
//! same in it gets a unit and a position of its own, locals `at` and `pos` set to "none" in front
//! of the loop: the call becomes `r = charCodeAtFrom(p, i, at, pos)`, then `at = i`,
//! `pos = r & 0xffffffff` and `d = (r as i64) >> 32`. Whatever `i` is, `charCodeAtFrom` answers
//! for it: a step when it is the last call's unit or the one after, a translation otherwise, so
//! nothing about `i` needs proving. The step needs only that `s` is the same string at every call
//! of the loop: then the last call's position is one in `s`. A string is immutable, so it changes
//! only when what holds it is assigned. `p` is `&l` for a local `l`, or a pointer to a string in
//! memory (a parameter, an array's element) that the loop does not assign:
//! - **A local** `l`, whose address goes nowhere but into whole locals and calls that cannot
//!   hand it back ([`escapes`]: a closure, nested function or callback that captures `l` holds
//!   its address in an environment and may assign it through that, so such a local has no
//!   cursor): the loop assigns no part of `l`, writes nothing through a pointer to it, copies no
//!   memory to one, and passes such a pointer to no call but `charCodeAtWide`, `charCodeAtFrom`
//!   and the runtime functions that only read a string they are handed (its clone and its byte
//!   slice). So the loop's own code is the only writer of `l`, and it writes nothing.
//! - **Memory**: anything there may hold the string, so the loop calls no Velt function but
//!   `charCodeAtWide` and `charCodeAtFrom` (which assign no string), and no runtime function that
//!   writes memory but those readers and the drop of a local's own string; it copies no memory
//!   and stores nothing to a string's words or of a string through a pointer.
//!
//! A loop that fails these keeps the plain call. The call of `charCodeAtWide` is there to be
//! found because the function is `@noInline`, and it stays so: a release build serves it from
//! std's object like every function std marks so. Once this pass has run, the backend must inline
//! `charCodeAtFrom` ([`Inline::Always`]), so a loop's step is a few compares and a byte load in
//! place. Where the object holds the translation, both are calls of it.
//!
//! Where lowering's test of the string's words in front of each such call can be made once in
//! front of the loop, a copy of the loop without the calls runs for ASCII text ([`ascii`]).

use std::sync::LazyLock;

use velt_vir::math::{CHAR_CODE_AT_ENTRY, CHAR_CODE_AT_FROM_ENTRY};
use velt_vir::vir::{
    AggLayout, BinOp, BlockId, Callee, Const, ExternId, FuncId, Function, Inline, Local, LocalDecl,
    Operand, Place, Program, Proj, Rvalue, Stmt, Terminator, Ty, STR_AGG,
};

use crate::invariant_reads::natural_loops;
use crate::locals::place_ty;
use crate::map_probe::region::{predecessors, Dominators};
use crate::noalias::add_block;
use crate::str_hooks::{is_clone_symbol, is_drop_symbol, Builds};
use crate::visit::successors_mut;

/// std's `charCodeAt` of text that is not ASCII, by its qualified name.
const WIDE: &str = velt_common::std_hook!(string_char_code_at);
/// std's `charCodeAt` stepping from a unit it read before.
const FROM: &str = velt_common::std_hook!(string_char_code_at_from);
/// `s.slice(a, b)` of text that is not ASCII, and the cut it makes: they read `s` (and write the
/// thread's last translation and its breadcrumbs, as `charCodeAtFrom` does) and write their result.
/// (Recognized, never called: the hook `string_slice` is std's own `sliceWide`.)
const SLICE_WIDE: &str = velt_common::std_item!(lang_string_positions, "sliceWide");
const CUT_WIDE: &str = velt_common::std_item!(lang_string_positions, "cutWide");
/// `sliceWide`'s prebuilt entry point.
static SLICE_ENTRY: LazyLock<String> =
    LazyLock::new(|| format!("{}string_slice", velt_common::std_hooks::prebuilt::PREFIX));

/// `charCodeAtFrom`'s `at` and `p` when there is nothing to step from (positions.velt `NO_UNIT`,
/// `NO_POS`).
const NO_UNIT: i64 = -2;
const NO_POS: u64 = 0xffff_ffff;

// std's `strClone(src, dst)` (`crate::str_hooks`) only reads the string it is handed first, which a
// loop may hand its string, as does std's `byteSlice(s, …, out)` (a function,
// `crate::borrowed_copies::byte_slices`); std's `strDrop` may drop a local's own string.

/// `charCodeAtWide` or `charCodeAtFrom`: a Velt function, or the object's entry point.
#[derive(Clone, PartialEq)]
enum Target {
    Func(FuncId),
    Extern(ExternId),
}

impl Target {
    fn callee(&self) -> Callee {
        match self {
            Target::Func(f) => Callee::Func(*f),
            Target::Extern(e) => Callee::Extern(*e),
        }
    }

    fn is(&self, callee: &Callee) -> bool {
        match (self, callee) {
            (Target::Func(a), Callee::Func(b)) => a == b,
            (Target::Extern(a), Callee::Extern(b)) => a == b,
            _ => false,
        }
    }
}

/// What the pass looks for in a program.
pub(crate) struct Cursor {
    /// The calls it gives a cursor and what it calls in their place: `charCodeAtWide` and
    /// `charCodeAtFrom`, as Velt functions, as the object's entry points, or both.
    pairs: Vec<(Target, Target)>,
    /// Per function: `charCodeAtWide` or `charCodeAtFrom`.
    translation: Vec<bool>,
    /// Per extern: std's `strClone` or `sliceWide` (prebuilt), or an entry point of the
    /// translation's object.
    reader: Vec<bool>,
    /// Per extern: the readers that write their result through their last argument (`strClone`,
    /// `sliceWide`).
    copier: Vec<bool>,
    /// Per function: std's `byteSlice`, `strClone`, `sliceWide` or `cutWide` (or an instance),
    /// which only read the string they are handed first and write their result through their
    /// out-pointer, the last argument.
    reader_fn: Vec<bool>,
    /// Per extern: std's `strDrop` (prebuilt).
    drop: Vec<bool>,
    /// Per function: std's `strDrop` compiled in.
    drop_fn: Vec<bool>,
    /// Per extern: a runtime function that writes nothing compiled code reads.
    quiet: Vec<bool>,
    /// Per function, and per extern: std's `strConcat`, `strAppend` or a builder's hook, which
    /// build strings only (#2223: a template's `escapeHtml` appends pieces of its parameter as it
    /// scans it).
    builds_fn: Vec<Option<Builds>>,
    builds: Vec<Option<Builds>>,
}

impl Cursor {
    /// `charCodeAtWide` and `charCodeAtFrom` in `program`, if it calls the first. Where the program
    /// calls the object's entry point, the object has the other one too: it is declared here.
    /// From now on the backend must inline `charCodeAtFrom`. `charCodeAtWide` stays `@noInline`:
    /// a release build serves the functions std marks so from its objects, and the program's VIR
    /// says which those are (`veltc` `std_cache`).
    pub(crate) fn find(program: &mut Program) -> Option<Cursor> {
        let func = |name: &str| {
            let name = velt_vir::mangle::mangle(name);
            (program.funcs.iter())
                .position(|f| f.symbol == name)
                .map(|i| FuncId(i as u32))
        };
        let ext = |program: &Program, name: &str| {
            (program.externs.iter())
                .position(|e| e.symbol == name)
                .map(|i| ExternId(i as u32))
        };
        let mut pairs = vec![];
        if let (Some(wide), Some(from)) = (func(WIDE), func(FROM)) {
            program.funcs[from.0 as usize].inline = Inline::Always;
            pairs.push((Target::Func(wide), Target::Func(from)));
        }
        if let Some(wide) = ext(program, CHAR_CODE_AT_ENTRY) {
            let from = match ext(program, CHAR_CODE_AT_FROM_ENTRY) {
                Some(e) => e,
                None => {
                    // Declared as the entry point beside it is.
                    let mut decl = program.externs[wide.0 as usize].clone();
                    decl.symbol = CHAR_CODE_AT_FROM_ENTRY.into();
                    decl.params = vec![Ty::Ptr, Ty::I64, Ty::I64, Ty::U64];
                    decl.ret = Ty::U64;
                    program.externs.push(decl);
                    ExternId(program.externs.len() as u32 - 1)
                }
            };
            pairs.push((Target::Extern(wide), Target::Extern(from)));
        }
        if pairs.is_empty() {
            return None;
        }
        // The calls a loop's string may be handed to (`charCodeAtFrom` is `@noInline` until this
        // pass).
        let names = [WIDE, FROM].map(velt_vir::mangle::mangle);
        let translation = (program.funcs.iter())
            .map(|f| names.contains(&f.symbol))
            .collect();
        let per_extern = |test: &dyn Fn(&str) -> bool| -> Vec<bool> {
            program.externs.iter().map(|e| test(&e.symbol)).collect()
        };
        let slices = [SLICE_WIDE, CUT_WIDE].map(velt_vir::mangle::mangle);
        let copier = |s: &str| is_clone_symbol(s) || s == *SLICE_ENTRY;
        Some(Cursor {
            pairs,
            translation,
            reader_fn: (program.funcs.iter())
                .map(|f| {
                    crate::borrowed_copies::byte_slices(&f.symbol)
                        || is_clone_symbol(&f.symbol)
                        || slices.contains(&f.symbol)
                })
                .collect(),
            reader: per_extern(&|s| {
                copier(s) || s == CHAR_CODE_AT_ENTRY || s == CHAR_CODE_AT_FROM_ENTRY
            }),
            copier: per_extern(&copier),
            drop: per_extern(&is_drop_symbol),
            drop_fn: (program.funcs.iter())
                .map(|f| is_drop_symbol(&f.symbol))
                .collect(),
            quiet: per_extern(&|s| velt_vir::math::effects(s).writes_nothing_visible()),
            builds_fn: (program.funcs.iter())
                .map(|f| crate::str_hooks::builds(&f.symbol))
                .collect(),
            builds: (program.externs.iter())
                .map(|e| crate::str_hooks::builds(&e.symbol))
                .collect(),
        })
    }
}

/// Give the calls of `charCodeAtWide` in `func`'s loops a unit and a position to step from;
/// returns whether any changed.
pub(crate) fn run(aggs: &[AggLayout], cursor: &Cursor, func: &mut Function) -> bool {
    let calls: Vec<usize> = (0..func.blocks.len())
        .filter(|&b| wide_call(cursor, &func.blocks[b].term).is_some())
        .collect();
    if calls.is_empty() {
        return false;
    }
    let preds = predecessors(func);
    let doms = Dominators::new(func, &preds);
    let Some(loops) = natural_loops(func, &preds, &doms) else {
        return false;
    };
    // Per call: the innermost loop around it whose string stays the same.
    let mut sites: Vec<(usize, usize)> = vec![];
    let mut held: Vec<(usize, Holder)> = vec![];
    for b in calls {
        let Some((p, _)) = wide_call(cursor, &func.blocks[b].term) else {
            continue;
        };
        let holder = holder_of(func, p, 4);
        let innermost = (0..loops.len())
            .filter(|&l| loops[l].body[b])
            .min_by_key(|&l| loops[l].size);
        if let Some(l) = innermost {
            if keeps(aggs, cursor, func, &loops[l].body, holder) {
                sites.push((b, l));
                held.push((b, holder));
            }
        }
    }
    if sites.is_empty() {
        return false;
    }
    // The loops whose calls' tests can be made in front of them, for an ASCII copy: the outermost
    // loop around calls over which every call's string stays the same, so that the test runs once
    // in front of the whole nest and the original nest is left as it was. Loops inside a chosen
    // one are not tried.
    let mut plans: Vec<Option<ascii::Plan>> = (0..loops.len()).map(|_| None).collect();
    let mut order: Vec<usize> = (0..loops.len()).collect();
    order.sort_by_key(|&l| std::cmp::Reverse(loops[l].size));
    let mut covered = vec![false; loops.len()];
    for l in order {
        let lp = &loops[l];
        let inside: Vec<(usize, Holder)> =
            held.iter().copied().filter(|&(b, _)| lp.body[b]).collect();
        if covered[l] || inside.is_empty() {
            continue;
        }
        if !inside
            .iter()
            .all(|&(_, h)| keeps(aggs, cursor, func, &lp.body, h))
        {
            continue;
        }
        if let Some(plan) = ascii::plan(func, &preds, &doms, lp, &inside) {
            for (m, inner) in loops.iter().enumerate() {
                covered[m] |= lp.body[inner.head];
            }
            plans[l] = Some(plan);
        }
    }
    // Per loop, the units and positions set in front of it. Those blocks first: a step block
    // added below continues where its call did, through the block in front of a loop it enters.
    let mut fronts: Vec<Vec<(Local, Local)>> = vec![vec![]; loops.len()];
    let mut steps = vec![];
    for &(b, l) in &sites {
        let at = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::I64, None));
        let pos = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::U64, None));
        let r = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::U64, None));
        let signed = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::I64, None));
        fronts[l].push((at, pos));
        steps.push((b, at, pos, r, signed));
    }
    let mut entries = vec![None; loops.len()];
    for (l, ks) in fronts.iter().enumerate() {
        if !ks.is_empty() || plans[l].is_some() {
            entries[l] = Some(in_front(func, &loops[l].body, loops[l].head, ks));
        }
    }
    // The copies after every block in front of a loop is in place: a copy's edges into another
    // loop then go through that loop's block, as its original's do. A copy of a nest takes the
    // blocks in front of its inner loops too.
    for (l, plan) in plans.iter().enumerate() {
        let (Some(plan), Some(entry)) = (plan, entries[l]) else {
            continue;
        };
        let inner: Vec<BlockId> = (0..loops.len())
            .filter(|&m| m != l && loops[l].body[loops[m].head])
            .filter_map(|m| entries[m])
            .collect();
        ascii::apply(func, &loops[l], plan, entry, &inner);
    }
    let copy = |l: Local| Operand::Copy(Place::local(l));
    for (b, at, pos, r, signed) in steps {
        let Some((_, from)) = wide_call(cursor, &func.blocks[b].term) else {
            unreachable!("ICE: a cursor site is a call of `charCodeAtWide`");
        };
        let from = from.clone();
        let Terminator::Call {
            callee,
            args,
            dest,
            next,
            ..
        } = &mut func.blocks[b].term
        else {
            unreachable!("ICE: a cursor site is a call");
        };
        let d = dest
            .replace(Place::local(r))
            .expect("ICE: a cursor site has a destination");
        let i = args[1].clone();
        *callee = from.callee();
        args.extend([copy(at), copy(pos)]);
        let after = *next;
        let stmts = vec![
            Stmt::Assign(Place::local(at), Rvalue::Use(i)),
            Stmt::Assign(
                Place::local(pos),
                Rvalue::Binary(
                    BinOp::BitAnd,
                    copy(r),
                    Operand::Const(Const::Int(NO_POS as i128), Ty::U64),
                ),
            ),
            Stmt::Assign(Place::local(signed), Rvalue::Cast(copy(r), Ty::I64)),
            Stmt::Assign(
                d,
                Rvalue::Binary(
                    BinOp::Shr,
                    copy(signed),
                    Operand::Const(Const::Int(32), Ty::I64),
                ),
            ),
        ];
        let step = add_block(func, stmts, Terminator::Goto(after));
        if let Terminator::Call { next, .. } = &mut func.blocks[b].term {
            *next = step;
        }
    }
    true
}

/// The string pointer of `term` and what to call in its place when it is
/// `d = charCodeAtWide(p, i)` with `p` a local.
fn wide_call<'c>(cursor: &'c Cursor, term: &Terminator) -> Option<(Local, &'c Target)> {
    let Terminator::Call {
        callee,
        args,
        dest: Some(d),
        ..
    } = term
    else {
        return None;
    };
    let (_, from) = cursor.pairs.iter().find(|(wide, _)| wide.is(callee))?;
    if args.len() != 2 || !d.proj.is_empty() {
        return None;
    }
    match &args[0] {
        Operand::Copy(p) if p.proj.is_empty() => Some((p.local, from)),
        _ => None,
    }
}

/// What holds the string `p` points to.
#[derive(Clone, Copy, PartialEq)]
enum Holder {
    /// The local `l`, `p` being `&l` (or a copy of it).
    Local(Local),
    /// A part of the local `l`, `p` being `&l.…` without a dereference (or a copy of it): the
    /// string of a `string | null` local. Kept as `l` is: a write to any part of `l` counts as
    /// one to the string, and a loop that assigns the pointer again assigns the same address.
    Field(Local),
    /// A local whose address escapes ([`escapes`]): something else may write it.
    Escaped,
    /// Memory: `p` is (a copy of) the pointer `root`, which the loop must not assign.
    Memory(Local),
}

/// What holds the string at pointer `p`: a local when `p` is assigned once, to `&l` or to a copy
/// of such a pointer (following at most `depth` copies); memory at `p` (or at the pointer it is a
/// copy of) otherwise.
fn holder_of(func: &Function, p: Local, depth: u32) -> Holder {
    // Assignments of the pointer itself (a write through it is a write to the string's
    // holder, which `keeps` looks for in the loop).
    let mut defs = vec![];
    each_def(func, &mut |dest, rv| {
        if dest.local == p && dest.proj.is_empty() {
            defs.push(rv.cloned());
        }
    });
    match defs.as_slice() {
        // A local whose address goes nowhere the loop's checks can't follow; one that escapes
        // (into a closure's environment, say, whose code, inlined or not, may assign it through
        // a pointer it loads back) has no cursor.
        [Some(Rvalue::AddrOf(l))] if l.proj.iter().all(|p| !is_deref(p)) => {
            match (escapes(func, l.local), l.proj.is_empty()) {
                (true, _) => Holder::Escaped,
                (false, true) => Holder::Local(l.local),
                (false, false) => Holder::Field(l.local),
            }
        }
        // A copy of another pointer (a parameter's, before copy propagation).
        [Some(Rvalue::Use(Operand::Copy(q)))] if q.proj.is_empty() && q.local != p && depth > 0 => {
            holder_of(func, q.local, depth - 1)
        }
        _ => Holder::Memory(p),
    }
}

/// Whether the address of local `l` may reach a place [`keeps`] does not follow. A pointer to `l`
/// goes into:
/// - a place that is not a whole local (a field, through a pointer: a closure's environment);
/// - a whole local whose address is taken, which code may then load through another pointer
///   (and copy by `MemCopy`);
/// - an aggregate's or an intrinsic's operand;
/// - a call that returns a pointer, which may be this one;
/// - a call through a function pointer, whose callee nothing here knows.
///
/// Every pointer to `l` [`pointers_to`] follows is assigned one of these ways or into a whole
/// local whose address is not taken, the only place it stays known.
fn escapes(func: &Function, l: Local) -> bool {
    let ptr = pointers_to(func, Holder::Local(l));
    let usage = crate::locals::Usage::of(func);
    let taken = |q: Local| (usage.locals.get(q.0 as usize)).is_some_and(|u| u.address_taken);
    let points = |op: &Operand| matches!(op, Operand::Copy(q) if q.proj.is_empty() && ptr[q.local.0 as usize]);
    for block in &func.blocks {
        for s in &block.stmts {
            let Stmt::Assign(dest, rv) = s else {
                continue;
            };
            let carried = match rv {
                Rvalue::AddrOf(q) => q.local == l,
                Rvalue::Use(op) | Rvalue::Cast(op, _) | Rvalue::Unary(_, op) => points(op),
                Rvalue::Binary(_, a, b) => points(a) || points(b),
                Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                    if ops.iter().any(points) {
                        return true;
                    }
                    false
                }
            };
            if carried && !dest.proj.is_empty() {
                return true;
            }
            if carried && taken(dest.local) {
                return true;
            }
        }
        if let Terminator::Call {
            callee, args, dest, ..
        } = &block.term
        {
            if !args.iter().any(points) {
                continue;
            }
            let hands_back = dest.as_ref().is_some_and(|d| {
                matches!(crate::locals::place_ty(&[], func, d), Some(Ty::Ptr) | None)
            });
            if hands_back {
                return true;
            }
            if matches!(callee, Callee::Ptr { .. }) {
                return true;
            }
        }
    }
    false
}

/// Every assignment of `func`: the place, and the rvalue (`None` for a call's destination).
fn each_def(func: &Function, f: &mut impl FnMut(&Place, Option<&Rvalue>)) {
    for block in &func.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(dest, rv) = s {
                f(dest, Some(rv));
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            f(d, None);
        }
    }
}

/// The locals that hold a pointer into what `holder` holds: assigned `&l` (or `&l.…`) for a
/// local, the root pointer for memory, or a copy of (or an offset from) such a local.
fn pointers_to(func: &Function, holder: Holder) -> Vec<bool> {
    let mut ptr = vec![false; func.locals.len()];
    let l = match holder {
        Holder::Local(l) | Holder::Field(l) => Some(l),
        Holder::Escaped => None,
        Holder::Memory(root) => {
            ptr[root.0 as usize] = true;
            None
        }
    };
    loop {
        let mut more = false;
        each_def(func, &mut |dest, rv| {
            let points = match rv {
                Some(Rvalue::AddrOf(q)) => Some(q.local) == l,
                Some(Rvalue::Use(Operand::Copy(q)) | Rvalue::Cast(Operand::Copy(q), _)) => {
                    q.proj.is_empty() && ptr[q.local.0 as usize]
                }
                Some(Rvalue::Binary(_, Operand::Copy(q), _)) => {
                    q.proj.is_empty() && ptr[q.local.0 as usize]
                }
                _ => false,
            };
            if points && dest.proj.is_empty() && !ptr[dest.local.0 as usize] {
                ptr[dest.local.0 as usize] = true;
                more = true;
            }
        });
        if !more {
            return ptr;
        }
    }
}

/// The locals whose address the pointer `root` may start from: through its assignments,
/// copies, casts and offsets (`ptradd`), to `&l`.
fn bases_of(func: &Function, root: Local) -> Vec<Local> {
    let mut seen = vec![false; func.locals.len()];
    let mut work = vec![root];
    let mut bases = vec![];
    while let Some(q) = work.pop() {
        if std::mem::replace(&mut seen[q.0 as usize], true) {
            continue;
        }
        each_def(func, &mut |dest, rv| {
            if dest.local != q || !dest.proj.is_empty() {
                return;
            }
            match rv {
                Some(Rvalue::AddrOf(l)) => bases.push(l.local),
                Some(
                    Rvalue::Use(Operand::Copy(r))
                    | Rvalue::Cast(Operand::Copy(r), _)
                    | Rvalue::Binary(_, Operand::Copy(r), _),
                ) if r.proj.is_empty() => work.push(r.local),
                _ => {}
            }
        });
    }
    bases
}

/// Is `op` the address of a local of the function's own (a pointer assigned once, to `&l`)?
fn local_address(func: &Function, op: &Operand) -> bool {
    addressed_local(func, op).is_some()
}

/// The local `op` is the address of, as [`local_address`].
fn addressed_local(func: &Function, op: &Operand) -> Option<Local> {
    match op {
        Operand::Copy(q) if q.proj.is_empty() => match holder_of(func, q.local, 4) {
            Holder::Local(l) | Holder::Field(l) => Some(l),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the string `holder` holds is the same at every call of the loop `body`.
fn keeps(
    aggs: &[AggLayout],
    cursor: &Cursor,
    func: &Function,
    body: &[bool],
    holder: Holder,
) -> bool {
    if matches!(holder, Holder::Escaped) {
        return false;
    }
    let ptr = pointers_to(func, holder);
    let memory = matches!(holder, Holder::Memory(_));
    let bases = match holder {
        Holder::Local(_) | Holder::Field(_) | Holder::Escaped => vec![],
        Holder::Memory(root) => bases_of(func, root),
    };
    let held = |pl: &Place| match holder {
        Holder::Local(l) | Holder::Field(l) => pl.local == l,
        Holder::Escaped => true,
        // The pointer to it assigned: another string from then on; or a local it points into.
        Holder::Memory(root) => {
            (pl.local == root && pl.proj.is_empty()) || bases.contains(&pl.local)
        }
    };
    let through = |pl: &Place| ptr[pl.local.0 as usize] && pl.proj.first().is_some_and(is_deref);
    let points = |op: &Operand| matches!(op, Operand::Copy(q) if ptr[q.local.0 as usize]);
    // A store through a pointer that may write a string in memory: a whole string (or a value of
    // a type unknown here), or a word of one.
    let string_store = |pl: &Place| {
        pl.proj.iter().any(is_deref)
            && (matches!(place_ty(aggs, func, pl), Some(Ty::Agg(_)) | None)
                || pl.proj.contains(&Proj::Deref(Ty::Agg(STR_AGG))))
    };
    for (b, block) in func.blocks.iter().enumerate() {
        if !body[b] {
            continue;
        }
        for s in &block.stmts {
            match s {
                Stmt::Assign(dest, _) => {
                    if held(dest) || through(dest) || (memory && string_store(dest)) {
                        return false;
                    }
                }
                Stmt::MemCopy { dst, .. }
                | Stmt::MemCopyDyn { dst, .. }
                | Stmt::MemSet { dst, .. } => {
                    if memory || points(dst) {
                        return false;
                    }
                }
                Stmt::Nop => {}
            }
        }
        let Terminator::Call {
            callee, args, dest, ..
        } = &block.term
        else {
            continue;
        };
        if dest
            .as_ref()
            .is_some_and(|d| held(d) || through(d) || (memory && string_store(d)))
        {
            return false;
        }
        // A string written through `a`: one the loop's string is not, a local of the function's
        // own that is neither the loop's string nor a local its pointer may address (`held`:
        // a base of its root).
        let own = |a: &Operand| match addressed_local(func, a) {
            Some(l) => !points(a) && !held(&Place::local(l)),
            None => false,
        };
        // std's string building hooks write only what `Builds` says and buffers of their own,
        // and run no code of the program: what they write must be the function's own.
        let builds = match callee {
            Callee::Func(f) => cursor.builds_fn.get(f.0 as usize).copied().flatten(),
            Callee::Extern(e) => cursor.builds.get(e.0 as usize).copied().flatten(),
            _ => None,
        };
        if let Some(builds) = builds {
            let written_own = match builds {
                Builds::Append => args.first().is_some_and(own),
                Builds::Concat => args.iter().skip(2).all(own),
                // Every pointer it is handed (the loop's string among them, which it might
                // write, is not one of the function's own).
                Builds::Builder => args.iter().all(|a| match a {
                    Operand::Copy(q) if place_ty(aggs, func, q) == Some(Ty::Ptr) => own(a),
                    _ => !points(a),
                }),
            };
            if !written_own {
                return false;
            }
            continue;
        }
        match callee {
            Callee::Func(f) if cursor.translation.get(f.0 as usize) == Some(&true) => {}
            // `byteSlice`, `strClone` and the slices of text that is not ASCII read their first
            // argument and write only their result, through their last.
            Callee::Func(f) if cursor.reader_fn.get(f.0 as usize) == Some(&true) => {
                if args.iter().skip(1).any(points) {
                    return false;
                }
                if memory && !args.last().is_some_and(own) {
                    return false;
                }
            }
            // `strDrop` compiled in: as its prebuilt extern below, which reads nothing.
            Callee::Func(f) if cursor.drop_fn.get(f.0 as usize) == Some(&true) => {
                if args.iter().any(points) {
                    return false;
                }
                let own_drop = args.first().is_some_and(|a| local_address(func, a));
                if memory && !own_drop {
                    return false;
                }
            }
            Callee::Extern(e) => {
                let e = e.0 as usize;
                let reader = cursor.reader.get(e) == Some(&true);
                let passes = args
                    .iter()
                    .enumerate()
                    .any(|(i, a)| points(a) && !(reader && i == 0));
                if passes {
                    return false;
                }
                let copies = cursor.copier.get(e) == Some(&true);
                if memory && copies && !args.last().is_some_and(own) {
                    return false;
                }
                let own_drop = cursor.drop.get(e) == Some(&true)
                    && args.first().is_some_and(|a| local_address(func, a));
                let harmless = reader || own_drop || cursor.quiet.get(e) == Some(&true);
                if memory && !harmless {
                    return false;
                }
            }
            _ => {
                if memory || args.iter().any(points) {
                    return false;
                }
            }
        }
    }
    true
}

fn is_deref(p: &Proj) -> bool {
    matches!(p, Proj::Deref(_))
}

/// Set the units and positions `ks` to "none" on every way into the loop `body` from outside
/// it, in a block that the edges into `head` from outside now go through (the blocks added in
/// front of other loops come after `body`'s, and none of them jumps to `head`). Returns that block.
fn in_front(func: &mut Function, body: &[bool], head: usize, ks: &[(Local, Local)]) -> BlockId {
    let head = BlockId(head as u32);
    let mut starts = vec![];
    for &(at, pos) in ks {
        starts.push(Stmt::Assign(
            Place::local(at),
            Rvalue::Use(Operand::Const(Const::Int(NO_UNIT as i128), Ty::I64)),
        ));
        starts.push(Stmt::Assign(
            Place::local(pos),
            Rvalue::Use(Operand::Const(Const::Int(NO_POS as i128), Ty::U64)),
        ));
    }
    let first = add_block(func, starts, Terminator::Goto(head));
    for (b, &inside) in body.iter().enumerate() {
        if inside {
            continue;
        }
        successors_mut(&mut func.blocks[b].term, &mut |t| {
            if *t == head {
                *t = first;
            }
        });
    }
    first
}

#[path = "char_cursor_ascii.rs"]
mod ascii;

#[cfg(test)]
#[path = "char_cursor_tests.rs"]
mod tests;
