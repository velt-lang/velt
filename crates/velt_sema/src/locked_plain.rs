//! Which `with`, `read` and `write` callbacks are known to make no record view
//! (`hir::Program::viewless_callbacks`, #7644). A record an `any` is converted to may be the live view of
//! a declared function, one for every task, which the module lock guards (velt_vir record_view.rs). So
//! in a program that makes such views every callback takes the module lock before its own lock, and tasks
//! with a lock each take turns, unless the callback is one of these.
//!
//! The list is of what is known, not a search for conversions: a callback that is missed waits a
//! little longer, one that is wrongly here could wait for ever. A body is on it when all of it is made of the
//! forms [`Plain::value`] and [`Plain::statement`] name: numbers, booleans and strings read, compared,
//! counted with and written to fields and variables of those types; a member of an `any` read by its name,
//! and made one of those types; and calls of the program's own functions whose bodies are on it
//! too. A form that isn't named, or is new, is not on it.
//!
//! A member read of an `any` runs no code of the program and converts nothing where no accessor and no
//! module state (a class's static field) has that name, and the program has no `Proxy` (nor a view of an
//! object, which is one), defines no property as it runs, and makes no record view whose values
//! are converted to records in turn. Nothing here drops the last reference to an object: only places of plain
//! types are written.

use rustc_hash::{FxHashMap, FxHashSet};

use super::locked_props::{has_body, record_of_records};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I};
use crate::hir::{Lit, PatKind, StmtKind as S, TyId, TyKind};

/// Those of `callbacks` that are known to make no record view. `targets`: the types the program
/// converts an `any` to.
pub(crate) fn viewless(cx: &Ctx, callbacks: &[DefId], targets: &[TyId]) -> FxHashSet<DefId> {
    if cx.loads_adt("Proxy") || cx.added_props {
        return FxHashSet::default();
    }
    if targets.iter().any(|&t| record_of_records(cx, t)) {
        return FxHashSet::default();
    }
    let mut plain = Plain {
        cx,
        names: None,
        calls: vec![],
    };
    // Each body looked at: whether it is made of plain forms, and what it calls.
    let mut bodies: FxHashMap<DefId, (bool, Vec<DefId>)> = FxHashMap::default();
    let mut todo: Vec<DefId> = callbacks.to_vec();
    while let Some(d) = todo.pop() {
        if bodies.contains_key(&d) {
            continue;
        }
        plain.calls.clear();
        let is = plain.body(d);
        let calls = std::mem::take(&mut plain.calls);
        if is {
            todo.extend(calls.iter().copied());
        }
        bodies.insert(d, (is, calls));
    }
    // One that calls one that isn't is none either.
    loop {
        let out: Vec<DefId> = (bodies.iter())
            .filter(|(_, (is, calls))| {
                *is && calls.iter().any(|c| !bodies.get(c).is_some_and(|b| b.0))
            })
            .map(|(&d, _)| d)
            .collect();
        if out.is_empty() {
            break;
        }
        for d in out {
            if let Some(b) = bodies.get_mut(&d) {
                b.0 = false;
            }
        }
    }
    (callbacks.iter().copied())
        .filter(|c| bodies.get(c).is_some_and(|b| b.0))
        .collect()
}

struct Plain<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// The names of the program's accessors and of its module state, once asked for.
    names: Option<FxHashSet<String>>,
    /// The functions the body looked at calls.
    calls: Vec<DefId>,
}

impl Plain<'_, '_> {
    /// Is the body of `d` made of plain forms, whose results are plain too?
    fn body(&mut self, d: DefId) -> bool {
        let cx = self.cx;
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            return false;
        };
        let own = cx
            .modules
            .get(cx.fn_info(d).module)
            .is_some_and(|m| !m.is_std);
        own && !f.is_async
            && !f.is_generator
            && self.scalar(f.ret)
            && has_body(cx, d)
            && self.block(&f.body.block)
    }

    fn block(&mut self, b: &Block) -> bool {
        velt_common::work_counts::add(velt_common::work_counts::Work::CheckedBlocks, 1);
        b.stmts.iter().all(|s| self.statement(&s.kind))
            && b.value.as_ref().is_none_or(|v| self.value(v))
    }

    fn statement(&mut self, s: &S) -> bool {
        match s {
            S::Let { init, .. } | S::Return(init) => init.as_ref().is_none_or(|e| self.value(e)),
            // `const o = b.f`, a second name for what lies there.
            S::LetPat { pat, init } => matches!(pat.kind, PatKind::Binding(..)) && self.value(init),
            S::Expr(e) => self.value(e),
            S::If { cond, then, els } => {
                self.value(cond) && self.block(then) && els.as_ref().is_none_or(|b| self.block(b))
            }
            S::While {
                cond, body, step, ..
            } => {
                self.value(cond) && self.block(body) && step.as_ref().is_none_or(|e| self.value(e))
            }
            S::Block(b) => self.block(b),
            S::Break(_) | S::Continue(_) => true,
            _ => false,
        }
    }

    /// Is `e` a plain form, with all in it?
    fn value(&mut self, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_) | E::Local(..) => true,
            E::Field { base, .. } => self.object(base) && self.value(base),
            E::Unary { expr, .. } => self.scalar(expr.ty) && self.value(expr),
            E::Cast(x) => self.scalar(e.ty) && self.scalar(x.ty) && self.value(x),
            E::WrapSome(x) => self.scalar(x.ty) && self.value(x),
            E::UnwrapSome(x, _) => self.value(x),
            E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => [lhs, rhs]
                .into_iter()
                .all(|x| self.scalar(x.ty) && self.value(x)),
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                let place = matches!(place.kind, E::Local(..) | E::Field { .. })
                    && self.scalar(place.ty)
                    && self.value(place);
                place && self.scalar(value.ty) && self.value(value)
            }
            E::If { cond, then, els } => self.value(cond) && self.value(then) && self.value(els),
            E::Block(b) => self.block(b),
            E::Call { callee, args } => self.call(e.ty, callee, args),
            _ => false,
        }
    }

    fn call(&mut self, ty: TyId, callee: &Callee, args: &[Expr]) -> bool {
        let form = match callee {
            Callee::Def(f, _) => {
                self.calls.push(*f);
                true
            }
            Callee::Intrinsic(I::AnyGet) => matches!(args, [x, key]
                if self.cx.dynamic(x.ty).is_some()
                    && matches!(&key.kind, E::Lit(Lit::Str(name)) if self.runs_nothing(name))),
            Callee::Intrinsic(I::AnyTo) => self.scalar(ty),
            Callee::Intrinsic(I::AnyTypeof) => true,
            _ => false,
        };
        form && args.iter().all(|a| self.value(a))
    }

    /// Is `e` an object whose fields are read where they lie: a class's instance or an object type's?
    fn object(&self, e: &Expr) -> bool {
        matches!(self.cx.ty.kind(e.ty), TyKind::Adt(d, _) if self.cx.adt(*d).is_some())
    }

    /// Is `t` a number, a boolean, a string or nothing (or one that may be absent), whose values run
    /// nothing as they are copied, compared, written as text or let go?
    fn scalar(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_) => true,
            TyKind::Option(x, _) => self.scalar(*x),
            _ => false,
        }
    }

    /// Does a read of member `name` of an `any` run no code of the program and reach no module state?
    fn runs_nothing(&mut self, name: &str) -> bool {
        let cx = self.cx;
        let names = self.names.get_or_insert_with(|| names_of_code(cx));
        // (An element of a list may be converted as it is read.)
        !names.contains(name) && !name.starts_with(|c: char| c.is_ascii_digit())
    }
}

/// The last part of the names of the program's accessors, and of its module state (a class's static
/// fields among it). Not std's: its accessors convert nothing to a record.
fn names_of_code(cx: &Ctx) -> FxHashSet<String> {
    let last = |name: &str| {
        let own = name.rsplit(['.', ':', ' ']).next();
        own.unwrap_or(name).to_string()
    };
    let std = |module: usize| cx.modules.get(module).is_some_and(|m| m.is_std);
    let mut out = FxHashSet::default();
    // Those of a finished unit are std's: reading one decodes it.
    for i in cx.unit_base as usize..cx.info.len() {
        match &cx.info[i] {
            DefInfo::Fn(f) if !std(f.module) && (f.is_getter || f.name.contains("get ")) => {
                out.insert(last(&f.name));
            }
            DefInfo::Global(g) if !std(g.module) && g.stored => {
                out.insert(last(&g.name));
            }
            DefInfo::Iface(x) => {
                let getters = x.methods.iter().filter(|m| m.is_getter);
                out.extend(getters.map(|m| last(&m.name)));
            }
            _ => {}
        }
    }
    out
}
