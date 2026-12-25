//! Conversions of dynamic values whose result is read and dropped before anything could change what
//! it was made from: a copy says the same as a view there and costs less, and a program with views
//! loads `Proxy` and is checked again.
//!
//! - read at once: `(v as Shape).items.length`;
//! - given to a parameter that is only read so, in a function that does nothing else in between
//!   (`function count(s: Shape) { return s.items.length; }`): no call, no `await`, no closure, no
//!   write but to its own variables, so the object is what it was at the call. The arguments after
//!   it, evaluated in between, do nothing either.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyId, TyKind, UseMode,
};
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
            && matches!(self.defs.get(d.0 as usize), Some(Some(Def::Fn(f))) if self.reads_local(f, i));
        out.params.insert((d, i), reads);
        reads
    }

    fn reads_local(&self, f: &FnDef, i: usize) -> bool {
        let Some(p) = f.params.get(i).map(|p| p.local) else {
            return false;
        };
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
