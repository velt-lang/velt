//! Whether a program may read the result of an override as the type the overridden method's
//! has: it calls the vtable slot on a value typed as a base class, or through an interface that
//! a base class implements. For the errors of generators (`slot_generators`).

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind, LocalDef, LocalId, Stmt, StmtKind, TyId, TyKind,
};
use crate::ownership::local_closures::walk;

/// Does the program call vtable slot `slot` where the value may be of the class of `over` and
/// is typed as a class it extends, or as an interface that one implements? Without such a call
/// nothing reads the result as the overridden method's.
pub(super) fn read_as_base(cx: &Ctx, slot: u32, over: DefId) -> bool {
    let mut bases = vec![];
    let mut cur = (cx.fn_info(over).owner.and_then(|d| cx.adt(d))).and_then(|a| a.base);
    while let Some((d, _)) = cur.and_then(|t| cx.class_of(t)) {
        bases.push(d);
        cur = cx.adt(d).and_then(|a| a.base);
    }
    let mut calls = Calls {
        cx,
        slot,
        bases,
        locals: &[],
        exact: vec![],
        entry: None,
        found: false,
        entries: FxHashSet::default(),
        values: FxHashSet::default(),
        bounds: FxHashSet::default(),
    };
    for (i, def) in cx.defs.iter().enumerate() {
        let Some(Def::Fn(f)) = def else { continue };
        let d = DefId(i as u32);
        calls.locals = &f.body.locals;
        calls.exact.clear();
        calls.entry = interface_entry(cx, d).then_some(d);
        walk::block(&f.body.block, &mut calls);
    }
    calls.found || calls.through_interface()
}

/// Is `d` an implementation's entry that calls the class's slot (`collect::impls`)? It is
/// reached through the interface alone.
fn interface_entry(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|f| f.name.contains(".<dyn "))
}

/// Finds the calls of vtable slot `slot` on a value of one of the classes `bases` that may be
/// of a subclass.
struct Calls<'a, 'c> {
    cx: &'a Ctx<'c>,
    slot: u32,
    bases: Vec<DefId>,
    locals: &'a [LocalDef],
    /// The body's constants that hold a `new C(…)` of one of `bases`: of that class itself.
    exact: Vec<LocalId>,
    /// The body is that of an implementation's entry.
    entry: Option<DefId>,
    found: bool,
    /// The implementations' entries that call the slot.
    entries: FxHashSet<DefId>,
    /// The implementations (`Program::impls`) an interface value is made with, of a value that
    /// may be of a subclass.
    values: FxHashSet<u32>,
    /// The interfaces called through a type parameter's bound, or that a dynamic value
    /// converts to.
    bounds: FxHashSet<DefId>,
}

impl Calls<'_, '_> {
    /// Is an entry that calls the slot reached by an interface value or a bound?
    fn through_interface(&self) -> bool {
        self.cx.impls.iter().enumerate().any(|(i, imp)| {
            let used = self.values.contains(&(i as u32)) || self.bounds.contains(&imp.iface);
            used && imp.methods.iter().any(|m| self.entries.contains(m))
        })
    }

    /// Is `e` an object of one of `bases` and of no subclass?
    fn is_exact(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::New { def, .. } => self.bases.contains(def),
            ExprKind::Local(l, _) => self.exact.contains(l),
            _ => false,
        }
    }

    fn dynamic(&self, t: TyId) -> bool {
        self.cx.dynamic(t).is_some() || self.cx.maybe_dynamic(t)
    }
}

impl walk::Visit for Calls<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let StmtKind::Let { local, init } = &s.kind {
            let new = init.as_ref().is_some_and(|e| self.is_exact(e));
            let kept = self.locals.get(local.0 as usize);
            if new && kept.is_some_and(|l| !l.mutable) {
                self.exact.push(*local);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let (callee, args) = match &e.kind {
            ExprKind::ToDyn { expr, impl_index } => {
                if !self.is_exact(expr) {
                    self.values.insert(*impl_index);
                }
                return;
            }
            ExprKind::Call { callee, args } => (callee, args),
            _ => return,
        };
        match callee {
            Callee::Virtual { slot } if *slot == self.slot => {}
            Callee::ParamMethod { iface, .. } => {
                self.bounds.insert(*iface);
                return;
            }
            _ => {
                let to = self.cx.ty.core(e.ty).unwrap_or(e.ty);
                if let &TyKind::Dyn(iface, _) = self.cx.ty.kind(to) {
                    if args.iter().any(|a| self.dynamic(a.ty)) {
                        self.bounds.insert(iface);
                    }
                }
                return;
            }
        }
        let Some(on) = args.first() else { return };
        // A receiver that is no class (a type parameter's value) may be of any.
        let class = self.cx.class_of(on.ty);
        if self.is_exact(on) || !class.is_none_or(|(d, _)| self.bases.contains(&d)) {
            return;
        }
        match self.entry {
            Some(d) => {
                self.entries.insert(d);
            }
            None => self.found = true,
        }
    }
}
