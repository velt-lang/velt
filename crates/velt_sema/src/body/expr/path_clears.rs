//! What may clear a path that a write narrowed (`x.a.b ??= v`, `Frame::written_paths`) before it
//! is given as an inferred result: a call that may run code of the program's, an `await`, and an
//! assignment to a field of a name the path has. A call of std's that is given no code of the
//! program's (`x.a.list.push(1)`, `console.log(…)`) doesn't count, nor does an assignment to a
//! variable or to another field.
//!
//! A proxy's trap and a conversion hook (`toString()`) are not counted, as they are not where a
//! path is read: when one clears the path, the read stops with a `TypeError`.

use rustc_hash::FxHashSet;
use velt_syntax::ast;

use super::assign_paths::strip_parens;
use crate::body::{FnCx, Frame};
use crate::hir::{self, Callee, DefId, ExprKind as H, LocalId, TyKind};
use crate::ownership::exclusive::intrinsic_code::{runs_program_code, Code};
use crate::visit_ref;

/// How much code that may clear a written path was checked, and how many loops were open, at some
/// point of a body.
pub(crate) type At = (u32, usize);

/// What of a body may have cleared the paths it wrote.
#[derive(Clone, Default)]
pub(crate) struct PathClears {
    /// The code checked so far that may, while a path was written.
    count: u32,
    /// Paths that may have been cleared in a branch whose facts hold after it.
    stale: FxHashSet<LocalId>,
    /// The closures made here that hold no such code.
    quiet: FxHashSet<DefId>,
}

/// The parts of std whose functions run code of the program's that no argument shows: operations
/// on an `any`, `Reflect` (which also writes the object it is given), and what is registered with
/// the process or run by the scheduler.
const RUNS_CODE: [&str; 6] = [
    "std/lang/hooks/any",
    "std/lang/proxy/",
    "std/prelude/dynamic",
    "std/prelude/process",
    "std/process/",
    "std/task/",
];

/// The parts of std whose objects hold no code of the program's. One of another class may (an
/// event target, a generator, a queue with a comparison), and any call on it may run it.
const HOLDS_NONE: [&str; 17] = [
    "std/collections/set",
    "std/encoding/",
    "std/lang/map/",
    "std/lang/record/",
    "std/lang/symbol/",
    "std/lang/typed_array/",
    "std/math/",
    "std/net/url/",
    "std/prelude/bigint/",
    "std/prelude/date",
    "std/prelude/errors",
    "std/prelude/map",
    "std/prelude/record",
    "std/prelude/set",
    "std/prelude/weak",
    "std/text/",
    "std/time/",
];

impl FnCx<'_, '_> {
    pub(crate) fn clears_now(&self) -> At {
        (self.f.clears.count, self.f.loops.len())
    }

    /// May `l`, a path that a write through a temporary narrowed (`Frame::written_paths`), have
    /// been cleared since that write, whatever was tested since? Also in a loop the write is
    /// outside of, whose later statements run before its first.
    pub(in crate::body) fn changed_since_write(&self, l: LocalId) -> bool {
        let at = self.f.written_paths.get(&l);
        at.is_some_and(|at| self.f.clears.stale.contains(&l) || *at != self.clears_now())
    }

    /// What the scope that ends here knows about `l` is passed on to the code after it.
    pub(crate) fn note_write_passed_on(&mut self, l: LocalId) {
        if self.changed_since_write(l) {
            self.f.clears.stale.insert(l);
        }
    }

    /// This function and those around it.
    fn frames(&self) -> impl Iterator<Item = &Frame> {
        std::iter::once(&self.f).chain(self.outer.iter())
    }

    /// Is a path written here or in a function around? Nothing else asks what may clear one.
    fn writes_paths(&self) -> bool {
        self.frames().any(|f| !f.written_paths.is_empty())
    }

    /// A call of function `d` was checked, also one that is not written as a call (a getter).
    pub(crate) fn note_called(&mut self, d: DefId) {
        if self.writes_paths() && !self.is_quiet_fn(d) {
            self.f.clears.count += 1;
        }
    }

    /// `e` was checked as `h`: a call, `new` or `await` that may clear a written path counts, and so
    /// does the read of a getter of an interface (an object literal's own, too).
    pub(crate) fn note_cleared_by(&mut self, e: &ast::Expr, h: &hir::Expr) {
        use ast::ExprKind as A;
        let clears = match e.kind {
            A::Await(_) => true,
            A::Call { .. } | A::New { .. } => self.writes_paths() && self.may_clear(h),
            A::Member { .. } => self.writes_paths() && self.runs_iface_getter(h),
            _ => false,
        };
        if clears && self.writes_paths() {
            self.f.clears.count += 1;
        }
    }

    /// A pattern takes a value apart by its properties, whose getters may clear a written path.
    pub(crate) fn note_getters_run(&mut self) {
        if self.writes_paths() {
            self.f.clears.count += 1;
        }
    }

    /// Is `h` the read of an interface's getter, not of one of its fields?
    fn runs_iface_getter(&self, h: &hir::Expr) -> bool {
        let H::Call {
            callee: Callee::Dyn { slot, .. },
            args,
        } = &h.kind
        else {
            return false;
        };
        // The slots of an interface's methods come before those of its fields.
        let iface = args.first().map(|a| self.cx.ty.kind(a.ty));
        matches!(iface, Some(TyKind::Dyn(i, _))
            if self.cx.iface(*i).is_some_and(|i| (*slot as usize) < i.methods.len()))
    }

    /// `e`, an assignment, `x++` or `delete`, is checked next: one to a field of a name that a
    /// written path has may clear the path, through whatever name the object has here.
    pub(crate) fn note_assigning(&mut self, e: &ast::Expr) {
        use ast::{BinaryOp as Op, ExprKind as A};
        crate::check_work::assigning_look();
        let target = match &e.kind {
            // Any other operator gives a number or text.
            A::Assign {
                op: None | Some(Op::And | Op::Or | Op::Nullish),
                target,
                ..
            } => target,
            A::Unary {
                op: ast::UnaryOp::Delete,
                expr,
            } => expr,
            _ => return,
        };
        if self.writes_paths() && self.may_clear_through(target) {
            self.f.clears.count += 1;
        }
    }

    /// Closure `def` was checked in `frame`, whose function this is again.
    pub(crate) fn note_closure(&mut self, def: DefId, frame: &Frame) {
        if frame.clears.count == 0 && self.writes_paths() {
            self.f.clears.quiet.insert(def);
        }
    }

    fn may_clear_through(&mut self, target: &ast::Expr) -> bool {
        let target = strip_parens(target);
        if let Some((_, prop)) = super::member::member_view(target) {
            return self.on_written_path(|name| name == prop.name);
        }
        match &target.kind {
            // (The paths of a variable that is assigned are not narrowed any more.)
            ast::ExprKind::Ident(_) => false,
            ast::ExprKind::Index { object, .. } => {
                let ty = self.peek_ty(object);
                let ty = ty.map(|t| self.cx.ty.core(t).unwrap_or(t));
                let array = ty.is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::Array(_)));
                // An element is on a path by its number, or by the variable that is its index.
                !array
                    || self.on_written_path(|name| {
                        name.starts_with(|c: char| c == '\0' || c.is_ascii_digit())
                    })
            }
            _ => true,
        }
    }

    /// Is a name of a written path one that `is` holds for?
    fn on_written_path(&self, is: impl Fn(&str) -> bool) -> bool {
        self.frames().any(|f| {
            let written = f.field_tokens.iter();
            let mut written = written.filter(|t| f.written_paths.contains_key(&t.token));
            written.any(|t| t.path.iter().any(|name| is(name)))
        })
    }

    /// May the checked `h` run code of the program's, except a trap or a conversion hook?
    fn may_clear(&self, h: &hir::Expr) -> bool {
        let mut clears = false;
        visit_ref::exprs_in(h, &mut |e| {
            clears |= match &e.kind {
                H::Call { callee, args } => {
                    let quiet = match callee {
                        Callee::Def(d, _) => self.is_quiet_fn(*d),
                        Callee::Intrinsic(i) => runs_program_code(*i) != Code::Calls,
                        _ => false,
                    };
                    !quiet || args.iter().any(|a| self.holds_code(a))
                }
                H::New { def, args, .. } => {
                    !self.cx.declared_in_std(*def) || args.iter().any(|a| self.holds_code(a))
                }
                H::Closure(d) => !self.f.clears.quiet.contains(d),
                H::Await(_) => true,
                _ => false,
            }
        });
        clears
    }

    /// May argument `a` of a function of std's hold code that it runs: a function, other than a
    /// closure written there, or an object of std's that keeps functions?
    fn holds_code(&self, a: &hir::Expr) -> bool {
        match &a.kind {
            H::Lit(_) | H::Closure(_) => false,
            H::WrapSome(x) => self.holds_code(x),
            _ => match self.cx.ty.kind(self.cx.ty.core(a.ty).unwrap_or(a.ty)) {
                TyKind::FnPtr { .. } => true,
                TyKind::Adt(d, _) => (self.cx.adt(*d)).is_some_and(|c| {
                    self.cx.scopes[c.module].is_std && !self.is_in(c.module, &HOLDS_NONE)
                }),
                _ => false,
            },
        }
    }

    /// Is `d` a function of std's that runs only code it is given?
    fn is_quiet_fn(&self, d: DefId) -> bool {
        let m = self.cx.fn_info(d).module;
        self.cx.scopes[m].is_std && !self.is_in(m, &RUNS_CODE)
    }

    fn is_in(&self, module: usize, parts: &[&str]) -> bool {
        let path = &self.cx.modules[module].path;
        parts.iter().any(|p| path.starts_with(p))
    }
}
