//! The functions of std's prebuilt object beside its hooks (velt_common `std_hooks/prebuilt.rs`
//! "Entries", #5249): which functions can be entries, in the object's world and in a program.

use std::sync::LazyLock;

use velt_common::std_hooks::prebuilt::{calls_out, entry_module};

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind};
use crate::hir::{self, Def, DefId, PassMode, TyId, TyKind};

/// The functions a program always defines itself: those std's objects call in it
/// (`prebuilt::calls_out`), those the optimizer finds by their symbol (velt_opt `heap_calls`), and
/// the one whose code tells lowering that the workers have isolates (velt_vir `module_state.rs`).
fn program_s_own(name: &str) -> bool {
    const BY_SYMBOL: [&str; 6] = [
        velt_common::std_hook!(sched_isolate_ask),
        velt_common::std_hook!(heap_alloc),
        velt_common::std_hook!(heap_realloc),
        velt_common::std_hook!(heap_free),
        velt_common::std_hook!(heap_exit),
        velt_common::std_hook!(process_exit),
    ];
    /// Asked of every function an entry could be, so the table of hooks is read once.
    static CALLED: LazyLock<Vec<String>> =
        LazyLock::new(|| calls_out().map(|h| h.qualified()).collect());
    BY_SYMBOL.contains(&name) || CALLED.iter().any(|h| h == name)
}

/// Does a value of type `t` cross as a parameter or a result of a prebuilt hook does?
fn crosses(kind: &TyKind, result: bool) -> bool {
    match kind {
        // An address (velt/ffi), a word as a number is.
        TyKind::Ptr(..) => true,
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => true,
        TyKind::Unit | TyKind::Never => result,
        _ => false,
    }
}

/// Can function `d` be an entry by its signature, before its body is checked?
pub(crate) fn may_be(cx: &Ctx, d: DefId) -> bool {
    let DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
        return false;
    };
    let ty = |t: TyId, result| crosses(cx.ty.kind(t), result);
    f.kind == FnKind::Free
        && f.owner.is_none()
        && f.generics.names.is_empty()
        && !f.is_async
        && !f.is_generator
        && f.intrinsic.is_none()
        && entry_module(&cx.modules[f.module].path)
        && !program_s_own(&f.name)
        && ty(f.ret, true)
        && f.params.iter().all(|p| ty(p.ty, false))
}

/// Function `d`, whose body is about to be checked, is an entry of the object the build links: its
/// stub, never checked, is all the program has of it, and lowering declares it. A string crosses
/// borrowed, and nothing is thrown ([`is_entry`] held in the object's world, compiled from the
/// same std files). Only in a program that has the executor, which is most of the object: another's
/// executable would grow by what it never runs.
pub(crate) fn take(cx: &mut Ctx, d: DefId) {
    let Some(entry) = cx.loads.and_then(|l| l.entries) else {
        return;
    };
    let unchecked =
        matches!(&cx.info[d.0 as usize], DefInfo::Fn(f) if f.state == BodyState::Unchecked);
    if !unchecked || cx.kept_entries.contains(&d) || !may_be(cx, d) {
        return;
    }
    if !crate::body::lazy_std::entries_linked(cx) {
        return;
    }
    let Some(sites) = entry(&cx.fn_info(d).name) else {
        return;
    };
    let modes: Vec<PassMode> = (cx.fn_info(d).params.iter())
        .map(|p| match cx.ty.kind(p.ty) {
            TyKind::Str => PassMode::Borrow,
            _ => PassMode::Copy,
        })
        .collect();
    let f = cx.fn_info_mut(d);
    for (p, mode) in f.params.iter_mut().zip(modes) {
        p.mode = mode;
    }
    f.fixed_modes = true;
    f.throws = None;
    f.state = BodyState::Done;
    let stub = crate::body::lazy_std::fn_stub(cx, d);
    cx.defs[d.0 as usize] = Some(stub);
    if cx.entries.is_empty() {
        // What the object's code notes: the program's own code takes the paths for it.
        let facts = cx
            .loads
            .and_then(|l| l.entry_facts)
            .map_or_else(Vec::new, |f| f());
        crate::body::lazy_std::note_facts(cx, &facts);
        cx.entry_facts = facts;
    }
    cx.entries.insert(d, sites);
}

/// Leaves out of `exported` (the functions C calls by name, `@export`, which are live whatever the
/// program calls) those of the executor's modules, where the build links the object: it has its
/// own, its threads' functions, which only its code hands to the system. One whose address the
/// program's code takes is live by that.
pub(crate) fn leave_exports(cx: &mut Ctx, exported: &mut rustc_hash::FxHashSet<DefId>) {
    use velt_common::std_hooks::prebuilt;
    let Some(entry) = cx
        .loads
        .and_then(|l| l.entries)
        .filter(|_| !exported.is_empty())
    else {
        return;
    };
    let there = crate::body::lazy_std::entries_linked(cx)
        && entry(velt_common::std_hook!(sched_start)).is_some();
    if there {
        let its = prebuilt::private(prebuilt::EXECUTOR);
        exported.retain(|&d| {
            !(cx.try_fn(d)).is_some_and(|f| its.contains(&cx.modules[f.module].path.as_str()))
        });
    }
}

/// Function `d` is the program's own, checked and compiled with it, though the object defines it
/// too: what it does decides something of the program (is a module constant it initializes a
/// value?), which must not depend on the object. Its stub goes, if it was taken already.
pub(crate) fn keep(cx: &mut Ctx, d: DefId) {
    if cx.loads.and_then(|l| l.entries).is_none() || !cx.kept_entries.insert(d) {
        return;
    }
    if cx.entries.remove(&d).is_some() {
        cx.fn_info_mut(d).state = BodyState::Unchecked;
        cx.defs[d.0 as usize] = None;
        crate::body::lazy_std::walk_again(cx, d);
    }
}

/// Is checked function `d` an entry of the object: its signature crosses, it throws nothing, and
/// it neither keeps nor changes a string it is given?
pub fn is_entry(p: &hir::Program, d: DefId) -> bool {
    let Some(Def::Fn(f)) = p.defs.get(d.0 as usize) else {
        return false;
    };
    let module = f.name.split_once("::").map_or("", |(m, _)| m);
    let ty = |t: TyId, result| crosses(p.types.kind(t), result);
    let plain = |t: TyId| matches!(p.types.kind(t), TyKind::Never);
    f.generics == 0
        && !f.is_async
        && !f.is_generator
        && f.self_ty.is_none()
        && f.captures.is_empty()
        && !f.name.contains('{')
        && entry_module(module)
        && !program_s_own(&f.name)
        && f.throws.is_none_or(plain)
        && ty(f.ret, true)
        && f.params.iter().all(|a| {
            ty(a.ty, false)
                && match p.types.kind(a.ty) {
                    TyKind::Str => a.mode == PassMode::Borrow,
                    _ => a.mode == PassMode::Copy,
                }
        })
}

/// The facts of a program (`noteStdUse`, `stdUsed`) std's code in `p` notes, and those it reads.
pub fn facts(p: &hir::Program) -> (Vec<String>, Vec<String>) {
    use crate::hir::{Callee, ExprKind as E, Intrinsic as I};
    let (mut noted, mut read) = (vec![], vec![]);
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Call {
                callee: Callee::Intrinsic(i @ (I::NoteStdUse | I::StdUsed)),
                args,
            } = &e.kind
            else {
                return;
            };
            if let Some(E::Lit(hir::Lit::Str(n))) = args.first().map(|a| &a.kind) {
                match i {
                    I::NoteStdUse => noted.push(n.clone()),
                    _ => read.push(n.clone()),
                }
            }
        });
    }
    for list in [&mut noted, &mut read] {
        list.sort_unstable();
        list.dedup();
    }
    (noted, read)
}

/// The functions whose address the checked code of `p` takes (`fnAddress`), by name: std tells
/// what a word is by comparing it with one, so a program has one copy of each.
pub fn addressed(p: &hir::Program) -> Vec<String> {
    use crate::hir::{Callee, ExprKind as E, Intrinsic as I};
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Call {
                callee: Callee::Intrinsic(I::FnAddress),
                args,
            } = &e.kind
            else {
                return;
            };
            if let Some(E::FnRef(d, _)) = args.first().map(|a| &a.kind) {
                if let Some(Def::Fn(f)) = p.defs.get(d.0 as usize) {
                    out.push(f.name.clone());
                }
            }
        });
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The functions of `p` whose checked code reads a symbol of a module constant, by name: a
/// symbol is the address of its record, of which a program has one copy.
pub fn symbolic(p: &hir::Program) -> Vec<String> {
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        let mut reads = false;
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            reads |= matches!(e.kind, hir::ExprKind::Global(_))
                && matches!(p.types.kind(e.ty), TyKind::Symbol);
        });
        if reads {
            out.push(f.name.clone());
        }
    }
    out
}

/// The functions of `p` whose checked code keeps an object of a class, or a value with one in it,
/// at an address (`slotPut`, `slotTake` and theirs), by name: the program lays its classes out by
/// what it does with them, so an object made by its copy of the function can't be read by another.
pub fn laid_out(p: &hir::Program) -> Vec<String> {
    use crate::hir::{Callee, ExprKind as E, Intrinsic as I};
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        let mut keeps = false;
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } = &e.kind
            else {
                return;
            };
            let value = match i {
                I::SlotTake => Some(e.ty),
                I::SlotPut | I::SlotStore => args.get(1).map(|a| a.ty),
                _ => None,
            };
            keeps |= value.is_some_and(|t| holds_object(p, t));
        });
        if keeps {
            out.push(f.name.clone());
        }
    }
    out
}

/// Is a value of type `t` an object of a class, or one with such an object in its elements?
fn holds_object(p: &hir::Program, t: TyId) -> bool {
    match p.types.kind(t) {
        TyKind::Adt(..) => true,
        TyKind::Array(e) | TyKind::Shared(e) => holds_object(p, *e),
        TyKind::Option(e, _) => holds_object(p, *e),
        TyKind::Tuple(ts) => ts.iter().any(|&t| holds_object(p, t)),
        _ => false,
    }
}
