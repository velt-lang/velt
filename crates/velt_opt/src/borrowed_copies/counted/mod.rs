//! Read-only copies of counted pointers borrow their source instead of sharing it (#1715).
//!
//! `const data = this.db.data;` gives the local its own reference to the array: lowering
//! increments the object's count word (`retain`, `lower/rc.rs`) and releases it where the local
//! dies (the count is 1: free it, else decrement). When nothing can free the object while the
//! local is still used, neither is needed: the source's own reference keeps the object alive,
//! as it does for call arguments (https://veltlang.com/docs/reference/memory/ "calls borrow"). The same holds for
//! any counted object (arrays, class objects) behind a pointer.
//!
//! A *family* is the pointer register the increment is made through (`r`, written once) and
//! the locals its value is copied into; *count pointers* are the registers holding a member's
//! address less 8 (the count word). A family is borrowed when, in the blocks that stay
//! reachable once its releases skip their freeing path:
//! - its increment is the only one, and its releases are the only other code that touches the
//!   count words: a branch on `count == 1` whose other side stores `count - 1`, or a call of drop
//!   glue that is that release out of line (`glue.rs`: `_Gdrop_Source(&src)` for a class
//!   object), given the address of a member, which is taken for nothing else;
//! - its values never leave it: a member is copied only into members, compared, read and
//!   written through, and passed to calls (which borrow it); it is never stored, returned, cast
//!   or put into an aggregate, and its address is taken only for release glue. A pointer into
//!   the object (`&(*m).rows`, a register written once) is a use wherever it goes, and leaves
//!   no more than a member does. Members other than `r` are only written with member values,
//!   null, or `r`'s own load repeated (the plain copy of a nullable field, which the share then
//!   overwrites with the same pointer);
//! - every path from the increment to a return passes a release that gives the increment's
//!   reference back (a member's null test that finds it null counts): so no call took the
//!   reference over, and no member was overwritten while holding it. Those releases are the
//!   *paired* ones. In a program that catches panics the same goes for a path that ends without
//!   returning (a panic, an unwind continued): the frame's cleanup releases what it owns, so a
//!   reference nothing gave back there went elsewhere (`held.f = f; panic(…)`, whose store is of
//!   a value read beside the family's), and outlives the frame. (Where a panic unwinds without
//!   pads, Windows x64, frames leak what they own, and this says nothing.) And in every program
//!   at least one release must be paired: with none, the reference went elsewhere on every
//!   path, whether it panics or loops for ever. A family may release more than it took: one whose root owns its object
//!   (`for (const b of bytes())`: the loop's copy and the temporary are one register by now)
//!   releases the owner's reference too, after the paired release. Such a release is the
//!   family's *own*, and stays (`pairing.rs`, #2455);
//! - no call that may free a counted object runs while the family holds the increment's
//!   reference and a member, or something read out of the
//!   object with no reference of its own, is still used after it (`for (const [o, n] of pairs)`
//!   reads `o` from the pair once, and `o` is the pair's to keep alive). Before the increment
//!   and after its release the object's count is what it was, so calls there change nothing;
//!   and a family with a release of its own on every path holds a second reference all along,
//!   which no call can give back, so its calls are not looked at. Only
//!   calls free: a release that drops the last reference frees the object (a runtime call), and
//!   so does drop glue. Calls that cannot: runtime functions that only read, allocation and
//!   buffer reallocation (a buffer is never a counted object), the string functions (they free
//!   only string buffers; also a string from a byte range of an array, which they only read),
//!   the math functions, calls that never return and are not handed a member (the family is
//!   not used after them; one that is handed a member runs with it, so it counts as freeing
//!   when its body may free at all), and Velt functions that make only such calls (`Frees`,
//!   computed callees first, after their own families are borrowed). In a program where
//!   freeing an object may run a `[Symbol.dispose]` ([`disposes`]), whether the object is used
//!   after the call doesn't matter: `const old = this.last; this.last = null; log("next")` with
//!   no count for `old` would run the hook before the log instead of where `old` dies.
//!
//! Then the increment and each paired release's decrement become `Nop`s and each paired
//! release's count test goes straight to the decrement's block (a glue call to its next block):
//! the freeing path is no longer reached and `simplify_cfg` removes it.

mod glue;
mod index;
#[cfg(test)]
mod tests;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{
    BinOp, BlockId, Callee, Const, ExternId, Function, Local, Operand, Place, Program, Proj,
    Rvalue, Stmt, Terminator, Ty,
};

use crate::callgraph::CallGraph;
use crate::locals::Usage;

/// std's copy, drop, append and concatenation of a string (`crate::str_hooks`), prebuilt or
/// compiled in: they free only string buffers, never a counted object, and run no code of the
/// program.
fn string_core(symbol: &str) -> bool {
    use crate::str_hooks::{is_append_symbol, is_clone_symbol, is_drop_symbol};
    is_clone_symbol(symbol) || is_drop_symbol(symbol) || is_append_symbol(symbol)
}

/// Runtime functions that free no counted object, besides those that write no memory compiled
/// code reads (`velt_vir::math::effects`): allocation, and the string functions, which free
/// only string buffers (never a counted object) and run no code of the program (an error's
/// message built for a throw: `corrupt(\`page ${n}\`)`).
const NO_FREE: [&str; 2] = ["velt_heap_alloc", "velt_heap_realloc"];

/// Whether a call of each callee may free a counted object.
pub(crate) struct Frees {
    /// Per function: whether its body makes a call that may free, on any path (also one that
    /// then never returns).
    funcs: Vec<bool>,
    /// Per function: whether some path through it returns (one imported from another unit,
    /// with no body here, may).
    returns: Vec<bool>,
    externs: Vec<bool>,
    /// Per function: drop glue that releases one counted pointer (glue.rs).
    glue: Vec<bool>,
    /// `velt_heap_free`, which frees a counted object's block through its count pointer.
    free: Option<ExternId>,
    /// Whether the program catches panics (it has cleanup pads, vir.rs invariant 14): what a
    /// path that never returns left in memory is read again.
    catches: bool,
    /// Whether freeing an object may run code of the program ([`disposes`]): when it is freed is
    /// seen then.
    disposes: bool,
}

/// Whether freeing an object may run a `[Symbol.dispose]` in `program`: a class of it has the
/// hook, or the program isn't whole (std's modules compiled into objects of their own, which are
/// handed objects of any program). Asked before any pass runs: once inlined into the drop, the
/// hook's function is gone.
pub(crate) fn disposes(program: &Program) -> bool {
    let whole = (program.funcs.iter()).any(|f| f.symbol == "velt_main" && !f.blocks.is_empty());
    !whole || (program.funcs.iter()).any(|f| f.symbol.contains(DISPOSE_HOOK))
}

/// How the method `[Symbol.dispose]` ends its class's functions' symbols.
const DISPOSE_HOOK: &str = "_5bSymbolM10dispose_5d";

impl Frees {
    /// Whether a call of `callee` may free a counted object while the caller's family is used:
    /// `handed` when the call is handed a member (the callee runs with it), else only when it
    /// is used after the call. A callee that never returns may free only while it runs, so it
    /// matters only when handed a member.
    fn may_free(&self, callee: &Callee, handed: bool) -> bool {
        match callee {
            Callee::Func(f) => {
                let i = f.0 as usize;
                (handed || self.returns.get(i).copied().unwrap_or(true))
                    && self.funcs.get(i).copied().unwrap_or(true)
            }
            Callee::Extern(e) => self.externs.get(e.0 as usize).copied().unwrap_or(true),
            Callee::Ptr(_) => true,
        }
    }

    /// Whether `func` makes a call that may free (see the module doc). Its callers may hand it
    /// a member, which it may hand on: a callee that never returns counts here too.
    fn frees(&self, func: &Function) -> bool {
        func.blocks.iter().any(|b| match &b.term {
            Terminator::Call { callee, .. } => self.may_free(callee, true),
            _ => false,
        })
    }
}

/// Borrow the families of every function, callees first; returns which functions changed.
/// `disposes`: whether freeing an object may run code of the program ([`disposes`]).
pub(crate) fn run(program: &mut Program, disposes: bool) -> Vec<bool> {
    // std's `slice` of non-ASCII text in its module's object (`super::runtime::slice_entry`): it cuts with
    // the functions above.
    let slice_entry = super::runtime::slice_entry();
    let externs = program
        .externs
        .iter()
        .map(|e| {
            let s = e.symbol.as_str();
            let safe = e.noreturn
                || NO_FREE.contains(&s)
                || string_core(s)
                || s == slice_entry
                || velt_vir::math::effects(s).writes_nothing_visible()
                || s.starts_with("velt_simd_")
                || s.starts_with("velt_atomic_")
                // A thread-local value is a number: reading or writing one frees nothing.
                || s.starts_with("velt_tls_");
            !safe
        })
        .collect();
    // std's slot of where the last error was thrown: compiled into another unit, its functions
    // have no body here.
    let throw_slot = [
        velt_vir::mangle::mangle(velt_common::std_hook!(set_thrown_at)),
        velt_vir::mangle::mangle(velt_common::std_hook!(fill_thrown_at)),
        velt_vir::mangle::mangle(velt_common::std_hook!(thrown_at)),
    ];
    let n = program.funcs.len();
    // A call of a function that never returns frees nothing its caller uses after it, only
    // what it is handed (`Frees::may_free`). One imported from another unit (no body here) may
    // return and do anything.
    let returns: Vec<bool> = (program.funcs.iter())
        .map(|f| {
            f.blocks.is_empty()
                || f.blocks
                    .iter()
                    .any(|b| matches!(b.term, Terminator::Return(_)))
        })
        .collect();
    let mut frees = Frees {
        funcs: vec![true; n],
        returns,
        externs,
        glue: program.funcs.iter().map(glue::release_glue).collect(),
        free: (program.externs.iter())
            .position(|e| e.symbol == "velt_heap_free")
            .map(|i| ExternId(i as u32)),
        catches: (program.externs.iter()).any(|e| velt_vir::eh::is_resume(&e.symbol)),
        disposes,
    };
    let mut changed = vec![false; n];
    for scc in CallGraph::of(program).sccs_bottom_up() {
        for &f in &scc {
            let func = &mut program.funcs[f.0 as usize];
            if !func.blocks.is_empty() && borrow_all(&frees, func) {
                // Drop the freeing paths now unreachable: the summary below must not see them.
                crate::simplify_cfg::run(func);
                changed[f.0 as usize] = true;
            }
        }
        // Least fixed point over the component: optimistic, then whatever calls a freer frees.
        // One imported from another unit may free, except std's `byteSlice` (its body is in std's
        // object in a release build), which allocates or shares and frees nothing, and std's
        // slot of the throw location (`throw_slot`).
        for &f in &scc {
            let func = &program.funcs[f.0 as usize];
            frees.funcs[f.0 as usize] = func.blocks.is_empty()
                && !super::byte_slices(&func.symbol)
                && !string_core(&func.symbol)
                && !throw_slot.contains(&func.symbol);
        }
        loop {
            let mut grew = false;
            for &f in &scc {
                let i = f.0 as usize;
                let f = &program.funcs[i];
                if !frees.funcs[i] && !string_core(&f.symbol) && frees.frees(f) {
                    frees.funcs[i] = true;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
    }
    changed
}

/// Borrow every family of `func` that allows it; returns whether anything changed.
fn borrow_all(frees: &Frees, func: &mut Function) -> bool {
    let writes_count = |s: &Stmt| matches!(s, Stmt::Assign(d, _) if count_word(d).is_some());
    if !(func.blocks.iter().flat_map(|b| &b.stmts)).any(writes_count) {
        return false;
    }
    let usage = Usage::of(func);
    let defs = single_defs(func, &usage);
    let index = index::Index::of(func);
    let mut cx = Cx {
        frees,
        func,
        usage: &usage,
        defs: &defs,
        index: &index,
        counted: FxHashSet::default(),
    };
    let mut increments: Vec<(Local, Point)> = vec![];
    for (bi, block) in cx.func.blocks.iter().enumerate() {
        for (si, s) in block.stmts.iter().enumerate() {
            increments.extend(cx.increment_root(s).map(|r| (r, (bi, si))));
        }
    }
    cx.counted = increments.iter().map(|&(r, _)| r).collect();
    let mut claimed: FxHashSet<Local> = FxHashSet::default();
    let mut found: Vec<(Family, FxHashSet<Point>)> = vec![];
    for (r, at) in increments {
        // A root of a family found is in no other (its members are claimed).
        if claimed.contains(&r) {
            continue;
        }
        let Some(mut family) = cx.family(r, at) else {
            continue;
        };
        if family.members.iter().any(|m| claimed.contains(m)) {
            continue;
        }
        if let Some(uses) = cx.paired(&mut family) {
            claimed.extend(family.members.iter().copied());
            found.push((family, uses));
        }
    }
    // A family's freeing path may run inside another's live range (the same array shared by a
    // method and by a callee inlined into it): decide them together, dropping those a call
    // still frees under until the rest agree.
    loop {
        let cut = analysis::cut_of(found.iter().map(|(f, _)| f));
        let reach = cx.reachable(&cut);
        let preds = cx.preds(&cut, &reach);
        let before = found.len();
        found.retain(|(f, uses)| f.owned || cx.unfreed(f, &cut, &reach, &preds, uses));
        if found.len() == before {
            break;
        }
    }
    if found.is_empty() {
        return false;
    }
    let edits: Vec<Edit> = found.iter().flat_map(|(f, _)| f.edits()).collect();
    for e in edits {
        match e {
            Edit::Nop(b, s) => func.blocks[b].stmts[s] = Stmt::Nop,
            Edit::Goto(b, to) => func.blocks[b].term = Terminator::Goto(to),
        }
    }
    true
}

impl Cx<'_> {
    /// Pairs `fam`'s increment with its releases, and returns the uses of its object, when
    /// everything but its calls allows it to borrow. The walk comes first: most families are
    /// refused by it, and it is the cheaper of the two.
    fn paired(&self, fam: &mut Family) -> Option<FxHashSet<Point>> {
        let uses = self.check(fam)?;
        if !self.pair(fam) {
            return None;
        }
        // The freeing paths of the releases that stay are reachable after all.
        match fam.own.is_empty() {
            true => Some(uses),
            false => self.check(fam),
        }
    }
}

/// A change to the function.
enum Edit {
    Nop(usize, usize),
    Goto(usize, BlockId),
}

/// A program point: block and statement index.
type Point = (usize, usize);

/// One release of a family: the block branching on `count == 1`, the block that decrements,
/// and the decrementing store in it; or a block calling release glue with a member's address
/// (`glue.rs`), and the call's next block.
#[derive(Clone, Copy)]
struct Release {
    test: usize,
    dec: BlockId,
    store: Option<Point>,
    /// The member whose reference it gives back.
    through: Local,
}

struct Family {
    /// The register the increment goes through (written once, by a load).
    root: Local,
    members: FxHashSet<Local>,
    /// Registers holding a member's address, only ever handed to release glue.
    glue_addrs: FxHashSet<Local>,
    /// Registers holding the address of a part of a member's object (`&(*m).rows`).
    derived: FxHashSet<Local>,
    /// Count pointers: registers holding a member less 8.
    counts: FxHashSet<Local>,
    /// The increment's store.
    inc: Point,
    /// The releases that give the increment's reference back (`pairing.rs`).
    releases: Vec<Release>,
    /// The releases that give back a reference the family has besides: they stay.
    own: Vec<Release>,
    /// The family has a reference of its own all the while the increment's is held, which
    /// nothing else can give back (`pairing.rs`).
    owned: bool,
    /// The blocks whose call runs while the increment's reference may be held.
    held_calls: FxHashSet<usize>,
    /// Statements that only compute the count changes (the increment's `add`, a release's load,
    /// test and `sub`).
    count_stmts: FxHashSet<Point>,
}

impl Family {
    fn edits(&self) -> Vec<Edit> {
        let mut e = vec![Edit::Nop(self.inc.0, self.inc.1)];
        for r in &self.releases {
            if let Some((b, s)) = r.store {
                e.push(Edit::Nop(b, s));
            }
            e.push(Edit::Goto(r.test, r.dec));
        }
        e
    }

    fn release_at(&self, b: usize) -> Option<&Release> {
        self.releases.iter().find(|r| r.test == b)
    }
}

/// The single whole-local definition of each register written once.
fn single_defs(func: &Function, usage: &Usage) -> FxHashMap<Local, Point> {
    let mut defs = FxHashMap::default();
    for (bi, block) in func.blocks.iter().enumerate() {
        for (si, s) in block.stmts.iter().enumerate() {
            if let Stmt::Assign(d, _) = s {
                if d.proj.is_empty() && usage.is_register(d.local) && usage.get(d.local).defs == 1 {
                    defs.insert(d.local, (bi, si));
                }
            }
        }
    }
    defs
}

struct Cx<'a> {
    frees: &'a Frees,
    func: &'a Function,
    usage: &'a Usage,
    defs: &'a FxHashMap<Local, Point>,
    index: &'a index::Index,
    /// The roots of every increment of the function.
    counted: FxHashSet<Local>,
}

/// `(*q as u64)`: the count word behind count pointer `q`.
fn count_word(p: &Place) -> Option<Local> {
    (p.proj == [Proj::Deref(Ty::U64)]).then_some(p.local)
}

fn local_of(op: &Operand) -> Option<Local> {
    match op {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

fn is_int(op: &Operand, v: i128) -> bool {
    matches!(op, Operand::Const(Const::Int(x), _) if x.get() == v)
}

impl Cx<'_> {
    fn rvalue_at(&self, at: Point) -> Option<&Rvalue> {
        match self.func.blocks.get(at.0)?.stmts.get(at.1)? {
            Stmt::Assign(_, rv) => Some(rv),
            _ => None,
        }
    }

    /// The defining rvalue of register `l` written once.
    fn def_of(&self, l: Local) -> Option<(Point, &Rvalue)> {
        let at = *self.defs.get(&l)?;
        Some((at, self.rvalue_at(at)?))
    }

    /// `q = ptradd r, -8`: `r`.
    fn count_base(&self, q: Local) -> Option<Local> {
        match self.def_of(q)?.1 {
            Rvalue::Binary(BinOp::PtrAdd, base, off) if is_int(off, -8) => local_of(base),
            _ => None,
        }
    }

    /// `(*q as u64) = n` with `n = add (*q as u64), 1` (or the `add` in place), `q` a count
    /// pointer of a register written once: that register.
    fn increment_root(&self, s: &Stmt) -> Option<Local> {
        let Stmt::Assign(dst, rv) = s else {
            return None;
        };
        let q = count_word(dst)?;
        let add = match rv {
            Rvalue::Use(op) => self.def_of(local_of(op)?)?.1,
            rv => rv,
        };
        let Rvalue::Binary(BinOp::Add, Operand::Copy(c), one) = add else {
            return None;
        };
        if count_word(c) != Some(q) || !is_int(one, 1) {
            return None;
        }
        let r = self.count_base(q)?;
        let ok = self.usage.is_register(r)
            && self.usage.get(r).defs == 1
            && (r.0 as usize) >= self.func.params.len()
            && self.func.locals[r.0 as usize].ty == Ty::Ptr;
        ok.then_some(r)
    }
}

mod analysis;
mod pairing;
