//! Conversions of dynamic values whose result is read and dropped before anything could change what
//! it was made from: a copy says the same as a view there and costs less, and a program with views
//! loads `Proxy` and is checked again.
//!
//! - read at once: `(v as Shape).items.length`;
//! - given to a parameter that is only read so, in a function that does nothing else in between
//!   (`function count(s: Shape) { return s.items.length; }`): no call, no `await`, no closure, no
//!   write but to its own variables, so the object is what it was at the call. The arguments after
//!   it, evaluated in between, do nothing either;
//! - without a cast, a variable's in such a function (`const s: Shape = x; return s.a.n + s.t;`,
//!   [`Ctx::leave_read_only`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind, TyId,
    TyKind, UseMode,
};
use crate::object_copies::holders::Holders;
use crate::visit_ref as visit;

use super::lists::converted;

/// The expressions whose value is only read, by address: noted at what reads them, which is visited
/// before them.
#[derive(Default)]
pub(super) struct Reads {
    read: FxHashSet<*const Expr>,
    /// Places written, and the fields within a path already looked at.
    done: FxHashSet<*const Expr>,
    /// Which parameters of a function are only read (`Ctx::reads_param`).
    params: FxHashMap<(DefId, usize), bool>,
}

/// The variables a conversion of a dynamic value is given to, with the span of the value.
struct Lets(Vec<(LocalId, Span)>);

impl visit::Visit for Lets {
    fn stmt(&mut self, s: &Stmt) {
        if let StmtKind::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if let E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args,
            } = &init.kind
            {
                self.0.extend(args.first().map(|a| (*local, a.span)));
            }
        }
    }
}

impl Reads {
    pub(super) fn only(&self, e: &Expr) -> bool {
        self.read.contains(&std::ptr::from_ref(e))
    }
}

impl Ctx<'_> {
    /// Notes what `e`, met before its parts, only reads.
    pub(super) fn note_reads(&self, e: &Expr, out: &mut Reads) {
        self.note_path(e, out);
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return;
        };
        // From the last on: those after one do nothing.
        for (i, a) in args.iter().enumerate().rev() {
            if self.reads_param(*d, i, out) {
                out.read.insert(std::ptr::from_ref(converted(a)));
            }
            if !self.quiet(a) {
                break;
            }
        }
    }

    /// Where `e` is a path of fields that ends in a primitive, and no place written, what it starts
    /// from is only read.
    fn note_path(&self, e: &Expr, out: &mut Reads) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                out.done.insert(std::ptr::from_ref(&**place));
            }
            E::Field { mode, .. } => {
                let written = out.done.contains(&std::ptr::from_ref(e));
                let mut at = e;
                while let E::Field { base, .. } = &at.kind {
                    at = converted(base);
                    out.done.insert(std::ptr::from_ref(at));
                }
                if !written && *mode != UseMode::BorrowMut && self.primitive_value(e.ty) {
                    out.read.insert(std::ptr::from_ref(at));
                }
            }
            _ => {}
        }
    }

    /// Is parameter `i` of `d` only read, and is it read before anything else can happen (module
    /// docs)?
    fn reads_param(&self, d: DefId, i: usize, out: &mut Reads) -> bool {
        if let Some(&known) = out.params.get(&(d, i)) {
            return known;
        }
        let reads = !std_def(self, d)
            && matches!(self.defs.get(d.0 as usize), Some(Some(Def::Fn(f)))
                if f.params.get(i).is_some_and(|p| self.reads_local(f, p.local)));
        out.params.insert((d, i), reads);
        reads
    }

    /// Does `f` only read its variable `p`, and nothing else in between?
    fn reads_local(&self, f: &FnDef, p: LocalId) -> bool {
        if f.is_async || f.is_generator {
            return false;
        }
        let (mut quiet, mut paths) = (true, Reads::default());
        let mut own: Vec<*const Expr> = vec![];
        visit::exprs(&f.body.block, &mut |e| {
            quiet &= self.does_nothing(e);
            self.note_path(e, &mut paths);
            if matches!(e.kind, E::Local(l, _) if l == p) {
                own.push(std::ptr::from_ref(e));
            }
        });
        quiet && own.iter().all(|e| paths.read.contains(e))
    }

    /// Takes the conversions without a cast whose variable is only read (module docs) out of those
    /// that may make a view (`Views::given`): they stay copies, which don't stop either. Not where
    /// an object converted has code of its own, which a copy runs for each field, read or not.
    pub(super) fn leave_read_only(&mut self) {
        let given = &self.object_impls.views.given;
        if given.is_empty() {
            return;
        }
        let at: FxHashSet<Span> = given.iter().map(|g| g.1).collect();
        let mut read: FxHashSet<Span> = FxHashSet::default();
        for i in 0..self.defs.len() {
            // Asked before a definition is read: reading one of std's unit decodes it.
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            let Some(Def::Fn(f)) = &self.defs[i] else {
                continue;
            };
            let mut lets = Lets(vec![]);
            visit::block(&f.body.block, &mut lets);
            for (local, span) in lets.0 {
                if at.contains(&span) && self.reads_local(f, local) {
                    read.insert(span);
                }
            }
        }
        if read.is_empty() {
            return;
        }
        let (sources, mut own) = (self.view_sources(), Holders::default());
        let mut plain: FxHashMap<TyId, bool> = FxHashMap::default();
        for (t, _) in self.object_impls.views.given.clone() {
            if let std::collections::hash_map::Entry::Vacant(e) = plain.entry(t) {
                let runs = |s: &TyId| {
                    self.may_be(*s, t) && own.holds(self, *s, &mut |cx, x| cx.computes(x))
                };
                e.insert(!sources.iter().any(runs));
            }
        }
        let views = &mut self.object_impls.views;
        views
            .given
            .retain(|g| !(read.contains(&g.1) && plain[&g.0]));
        let kept: FxHashSet<TyId> = views.given.iter().map(|g| g.0).collect();
        // A type that only such conversions are to stops none.
        let targets: FxHashSet<TyId> = (views.targets.iter().chain(&views.members))
            .copied()
            .collect();
        views
            .fills
            .retain(|t| kept.contains(t) || targets.contains(t) || !plain.contains_key(t));
    }

    /// May a read of a field of an object of type `x` run code: has it an accessor?
    fn computes(&mut self, x: TyId) -> bool {
        if self.literal_struct(x) {
            return true;
        }
        match self.ty.kind(x) {
            TyKind::Dyn(..) => self.dynamic(x).is_none(),
            _ if self.view_class(x) => {
                (self.class_members(x).iter()).any(|m| m.1.is_some() || m.2.is_some())
            }
            _ => self.class_of(x).is_some(),
        }
    }

    /// Does evaluating `e` change nothing and run no other code?
    fn quiet(&self, e: &Expr) -> bool {
        let mut quiet = true;
        visit::exprs_in(e, &mut |e| quiet &= self.does_nothing(e));
        quiet
    }

    /// [`Self::quiet`] of `e` without its parts.
    fn does_nothing(&self, e: &Expr) -> bool {
        match &e.kind {
            // An operation on primitives (`console.log(n)`, a template), or the conversion itself.
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => {
                matches!(i, Intrinsic::AnyTo | Intrinsic::Share)
                    || args.iter().all(|a| self.primitive_value(a.ty))
            }
            E::Call { .. } | E::New { .. } | E::Await(_) | E::Closure(_) => false,
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                matches!(place.kind, E::Local(..)) && self.primitive_value(place.ty)
            }
            _ => true,
        }
    }

    /// Is a value of type `t` a string, a number or a boolean, which holds no object?
    fn primitive_value(&self, t: TyId) -> bool {
        matches!(
            self.ty.kind(t),
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Literal(_)
        )
    }
}
