//! The roots of E1 (`super::worker_writes`, #5224) in one body: a copy of it where each of the
//! app's module-level variables it reads is a local of its own, and where a call whose value may
//! be one (`getStore()` of `function getStore() { return store; }`, a part of one too) is followed
//! by a read of that local, so that what the caller changes through the call's value is a change
//! of the variable (`getStore().items.push(k)`). The functions a call may run are its callee, the
//! methods a call through a slot may pick, and the program's function values a call through a
//! function value may run (`targets`); what each returns is found once per check, a recursive
//! call returning nothing more.
//!
//! A function the app declares is a root too where its value is taken (`tag as any`): a property
//! the program gives one (`(tag as any).hits = 1`) is kept for the function, once for the
//! process in Node, and by each worker for its own copies (#5423).

use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalDef, LocalId, Stmt, StmtKind as S,
    TyId, TyKind, UseMode,
};
use crate::visit::VisitMut;
use crate::WorkerClass;

use super::changes::{Memo, Root, Roots};
use super::module_installs::initializer;
use super::reach::{reached_locals, reaches, Values};
use super::targets::{self, Literals, Read};
use super::worker_uses::{callback_way, made, shared, Way};

/// One of the app's variables a value may be: the variable, and whether the value may be the
/// variable's value itself (`false`: a new value that may hold a part of it, `[store.items]`).
pub(super) type Slot = (DefId, bool);

/// The app's variables each function's value may be, by function.
pub(super) type Returns = FxHashMap<DefId, Vec<Slot>>;

/// A body's copy with its roots: the variable each new local stands for, and the roots.
pub(super) struct Rooted {
    pub copy: FnDef,
    pub slots: Vec<(DefId, LocalId)>,
    pub roots: Roots,
}

/// Is `d` a module-level variable of the app's (`WorkerClass::App`)?
pub(super) fn app_slot(cx: &Ctx, d: DefId) -> bool {
    cx.global(d).is_some_and(|g| {
        g.stored
            && g.name != velt_syntax::ast::IMPORT_META
            && (cx.modules.get(g.module)).is_some_and(|m| m.worker_class == WorkerClass::App)
    })
}

/// Is `d` a declared function whose properties are the app's state? One of the app's or of a
/// `workers.process` module, whose variables alone every worker shares.
pub(crate) fn app_props(cx: &Ctx, d: DefId) -> bool {
    let class = cx.try_fn(d).map(|i| cx.modules[i.module].worker_class);
    matches!(class, Some(WorkerClass::App | WorkerClass::Process))
}

/// The name, type and declaration of root `d` (a variable, or a function's value).
fn root_of(cx: &mut Ctx, d: DefId) -> Option<(String, TyId, velt_common::Span)> {
    if let Some(g) = cx.global(d) {
        return Some((g.name.clone(), g.ty, g.src.span));
    }
    let i = cx.try_fn(d)?;
    let name = i.name.rsplit("::").next().unwrap_or(&i.name).to_string();
    let span = i.name_span;
    let params = match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => f.params.iter().map(|p| p.ty).collect(),
        _ => vec![],
    };
    Some((name, super::call_sites::fn_value_type(cx, d, params), span))
}

/// Is `d` a function of the app's code (its module of class `App`: the program's, or of a
/// dependency `workers.checked` names)?
pub(super) fn app_fn(cx: &Ctx, d: DefId) -> bool {
    let app = cx.try_fn(d).map(|i| i.module);
    app.is_some_and(|m| cx.modules[m].worker_class == WorkerClass::App)
}

/// The functions a call of `callee` with `args` may run (module docs).
pub(super) fn call_targets(
    cx: &mut Ctx,
    lits: &Literals,
    callee: &Callee,
    args: &[Expr],
) -> Vec<DefId> {
    match callee {
        Callee::Def(d, _) => vec![*d],
        Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
            let t = targets::method_targets(cx, lits, callee, args).unwrap_or_default();
            t.into_iter().map(|(g, _)| g).collect()
        }
        Callee::Indirect(fv) => {
            let (want, read, ret) = match cx.ty.kind(fv.ty) {
                TyKind::FnPtr { params, ret, .. } => (params.clone(), Read::Typed, Some(*ret)),
                _ => (args.iter().map(|a| a.ty).collect(), Read::Untyped, None),
            };
            let t = targets::value_targets(cx, lits, &want, read, 0).unwrap_or_default();
            (t.into_iter().map(|(g, _)| g))
                .filter(|&g| ret.is_none_or(|r| targets::returns(cx, g, r)))
                .collect()
        }
        _ => vec![],
    }
}

/// Body `f`'s copy with its roots (module docs).
pub(super) fn rooted(cx: &mut Ctx, f: &FnDef, lits: &Rc<Literals>, rets: &mut Returns) -> Rooted {
    let mut copy = f.clone();
    let mut v = AsRoots {
        cx,
        lits,
        rets,
        base: copy.body.locals.len() as u32,
        slots: vec![],
        wrapped: false,
    };
    crate::visit::block(&mut copy.body.block, &mut v);
    let AsRoots { cx, slots, .. } = v;
    let mut out = Rooted {
        copy,
        slots: vec![],
        roots: FxHashMap::default(),
    };
    for (d, direct) in slots {
        let Some((name, ty, span)) = root_of(cx, d) else {
            continue;
        };
        let local = LocalId(out.copy.body.locals.len() as u32);
        out.copy.body.locals.push(LocalDef {
            name,
            ty,
            mutable: true,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        });
        out.slots.push((d, local));
        out.roots.insert(local, (Root { local, ty }, direct));
    }
    out
}

/// The app's variables function `g`'s value may be or hold a part of (module docs).
fn returned(cx: &mut Ctx, g: DefId, lits: &Rc<Literals>, rets: &mut Returns) -> Vec<Slot> {
    if let Some(r) = rets.get(&g) {
        return r.clone();
    }
    rets.insert(g, vec![]);
    if !app_fn(cx, g) {
        return vec![];
    }
    // A body being looked at further up (a recursive call) returns nothing more.
    let Some(Def::Fn(f)) = cx.defs[g.0 as usize].take() else {
        return vec![];
    };
    let r = rooted(cx, &f, lits, rets);
    cx.defs[g.0 as usize] = Some(Def::Fn(f));
    let mut out = vec![];
    if !r.roots.is_empty() {
        let mut memo = Memo {
            lits: lits.clone(),
            held: true,
            ..Memo::default()
        };
        let taint = reached_locals(cx, &r.copy, &r.roots, &mut memo);
        for x in &Values::given(&r.copy).0 {
            let Some((root, direct)) = reaches(cx, x, &taint, &mut memo) else {
                continue;
            };
            let Some(&(d, _)) = r.slots.iter().find(|s| s.1 == root.local) else {
                continue;
            };
            match out.iter_mut().find(|s: &&mut Slot| s.0 == d) {
                Some(s) => s.1 |= direct && !r.copy.is_generator,
                // A generator is new, what it yields isn't.
                None => out.push((d, direct && !r.copy.is_generator)),
            }
        }
        // The variable itself first: a caller's change through it is the one reported.
        out.sort_by_key(|s| !s.1);
    }
    rets.insert(g, out.clone());
    out
}

/// Makes each of the app's variables a read of its local, and follows each call whose value may
/// be one by a read of that local (module docs).
struct AsRoots<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    lits: &'a Rc<Literals>,
    rets: &'a mut Returns,
    /// The first new local's index: `slots[i]` reads as local `base + i`.
    base: u32,
    slots: Vec<Slot>,
    /// The call just put in a block: the next expression visited, not wrapped again.
    wrapped: bool,
}

impl AsRoots<'_, '_> {
    fn local(&mut self, d: Slot) -> LocalId {
        let i = match self.slots.iter().position(|&s| s == d) {
            Some(i) => i,
            None => {
                self.slots.push(d);
                self.slots.len() - 1
            }
        };
        LocalId(self.base + i as u32)
    }
}

impl VisitMut for AsRoots<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        if std::mem::take(&mut self.wrapped) {
            return;
        }
        match &e.kind {
            E::Global(d) if app_slot(self.cx, *d) => {
                e.kind = E::Local(self.local((*d, true)), UseMode::Borrow);
            }
            E::FnRef(d, _) if app_props(self.cx, *d) => {
                e.kind = E::Local(self.local((*d, true)), UseMode::Borrow);
            }
            E::Call { callee, args } => {
                let mut fns = call_targets(self.cx, self.lits, callee, args);
                // `p.then(f)` is a promise of what `f` returns.
                if callback_way(self.cx, callee) == Way::Settled {
                    fns.extend(args.iter().filter_map(|a| match shared(a).kind {
                        E::Closure(k) | E::FnRef(k, _) => Some(k),
                        E::Global(g) => made(initializer(self.cx, g)?),
                        _ => None,
                    }));
                }
                let slot = fns
                    .into_iter()
                    .find_map(|g| returned(self.cx, g, self.lits, self.rets).first().copied());
                let Some(slot) = slot else { return };
                let Some((_, ty, _)) = root_of(self.cx, slot.0) else {
                    return;
                };
                let local = self.local(slot);
                let span = e.span;
                let call = std::mem::replace(&mut e.kind, E::Local(local, UseMode::Borrow));
                let call = Expr {
                    kind: call,
                    ty: e.ty,
                    span,
                };
                let value = Expr {
                    kind: E::Local(local, UseMode::Borrow),
                    ty,
                    span,
                };
                e.kind = E::Block(Block {
                    stmts: vec![Stmt {
                        kind: S::Expr(call),
                        span,
                    }],
                    value: Some(Box::new(value)),
                    span,
                });
                self.wrapped = true;
            }
            _ => {}
        }
    }
}
