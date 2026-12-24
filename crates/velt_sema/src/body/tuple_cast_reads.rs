//! A tuple asserted to another tuple type in generic code (`e as [T, number]`) is a view of the
//! tuple, whose reads go through a test of its header; where nothing can tell the two apart, a
//! plain copy of the elements does the same for less. That is so when the result is only read,
//! element by element, and nothing writes the tuple meanwhile:
//!
//! - an element read of the assertion itself (`(e as [T, number])[1]`), or its destructuring
//!   (`const [a, n] = e as [T, number]`);
//! - `const v = e as [T, number]` whose every use reads an element (`v[1]`), where all the code
//!   from there to the last use only reads tuples, computes and stores to locals. Any other
//!   function's call, a store to a field or an element, an `await` or a loop over an iterator may
//!   write the tuple, so the view stays.
//!
//! The view's form (`expr/narrowing_casts.rs` `tuple_assertion`) has the conversions of the
//! elements beside it, as checks; the copy is the tuple of them.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Expr, ExprKind as E, Intrinsic, LocalId, Pat, PatKind, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::visit::{self, VisitMut};
use crate::visit_ref;

/// Makes the views in `b` that only element reads follow copies (module docs).
pub(super) fn copy_where_read(cx: &Ctx, b: &mut Block) {
    let mut views = false;
    visit_ref::exprs(b, &mut |e| views |= is_view(cx, e));
    if views {
        let mut c = Copies {
            cx,
            written: FxHashSet::default(),
        };
        c.lets(b);
        visit::block(b, &mut c);
    }
}

struct Copies<'a, 'b> {
    cx: &'a Ctx<'b>,
    /// The expressions a written place goes through, by address: nothing moves them meanwhile.
    written: FxHashSet<*const Expr>,
}

impl VisitMut for Copies<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            S::If { then, els, .. } => {
                self.lets(then);
                els.iter_mut().for_each(|b| self.lets(b));
            }
            S::While { body, .. } | S::ForOf { body, .. } => self.lets(body),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.lets(body);
                catch.iter_mut().for_each(|(_, b)| self.lets(b));
                finally.iter_mut().for_each(|b| self.lets(b));
            }
            S::Block(b) => self.lets(b),
            // `const [a, n] = e as [T, number]` reads the elements at once.
            S::LetPat { pat, init } if takes_elements(pat) && is_view(self.cx, init) => {
                to_copy(init);
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let at: *const Expr = e;
        match &mut e.kind {
            E::Block(b) => self.lets(b),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let mut p: &Expr = place;
                loop {
                    self.written.insert(p);
                    match &p.kind {
                        E::Field { base, .. } | E::Index { base, .. } => p = base,
                        E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } => p = x,
                        _ => break,
                    }
                }
            }
            E::Field { base, .. } if !self.written.contains(&at) && is_view(self.cx, base) => {
                to_copy(base);
            }
            _ => {}
        }
    }
}

impl Copies<'_, '_> {
    /// The `const v = e as [T, number]` of `b` itself.
    fn lets(&self, b: &mut Block) {
        for i in 0..b.stmts.len() {
            let view = match &b.stmts[i].kind {
                S::Let {
                    local,
                    init: Some(init),
                } => is_view(self.cx, init) && self.only_read(*local, b, i + 1),
                _ => false,
            };
            if let (true, S::Let { init: Some(e), .. }) = (view, &mut b.stmts[i].kind) {
                to_copy(e);
            }
        }
    }

    /// Does the code of `b` from its statement `from` on only read elements of the tuple `v`, with
    /// nothing before the last read that may write a tuple?
    fn only_read(&self, v: LocalId, b: &Block, from: usize) -> bool {
        let mut r = Reads {
            c: self,
            v,
            uses: 0,
            reads: 0,
            quiet: true,
            closures: false,
        };
        let mut told = false;
        for s in &b.stmts[from..] {
            let before = r.uses;
            visit_ref::stmt(s, &mut r);
            told |= r.uses > before && !r.quiet;
        }
        if let Some(e) = &b.value {
            let before = r.uses;
            visit_ref::expr(e, &mut r);
            told |= r.uses > before && !r.quiet;
        }
        !told && !r.closures && r.uses == r.reads
    }

    /// Does `e` itself, without its parts, write no tuple and run no code that may?
    fn quiet(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_)
            | E::Local(..)
            | E::Unary { .. }
            | E::Binary { .. }
            | E::Logical { .. }
            | E::If { .. }
            | E::Block(_)
            | E::Tuple(_)
            | E::Match { .. }
            | E::WrapSome(_)
            | E::UnwrapSome(..)
            | E::UnwrapVariant { .. } => true,
            E::Field { base, .. } => matches!(self.cx.ty.kind(base.ty), TyKind::Tuple(_)),
            E::Cast(x) => self.plain(x.ty) && self.plain(e.ty),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                matches!(place.kind, E::Local(..))
            }
            // Of numbers and text, by which nothing reaches a tuple.
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => is_quiet(i) && args.iter().all(|a| self.plain(a.ty)),
            _ => false,
        }
    }

    /// A number, a `boolean` or a `string`.
    fn plain(&self, t: TyId) -> bool {
        matches!(
            self.cx.ty.kind(t),
            TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Str
        )
    }
}

/// Is `i`, of numbers and text, computed or printed without other code running meanwhile? (A
/// `yield` is an intrinsic too, and whoever reads the generator may write the tuple.)
fn is_quiet(i: &Intrinsic) -> bool {
    use Intrinsic as I;
    matches!(
        i,
        I::Print
            | I::PrintErr
            | I::ToString
            | I::StrConcat
            | I::StrLen
            | I::StrByteLen
            | I::StrAt
            | I::StrCharCodeAt
            | I::Truthy
            | I::Sqrt
            | I::Floor
            | I::Ceil
            | I::Round
            | I::Trunc
            | I::FAbs
    )
}

/// What the code after a `const v` does with `v`.
struct Reads<'a, 'b, 'c> {
    c: &'a Copies<'b, 'c>,
    v: LocalId,
    uses: u32,
    /// Those that read an element.
    reads: u32,
    /// Has nothing so far that may write a tuple?
    quiet: bool,
    /// A closure's body isn't here, and may use `v`.
    closures: bool,
}

impl visit_ref::Visit for Reads<'_, '_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        // The iterator's `next` runs.
        self.quiet &= !matches!(s.kind, S::ForOf { .. });
    }

    fn expr(&mut self, e: &Expr) {
        let is_v = |x: &Expr| matches!(x.kind, E::Local(l, _) if l == self.v);
        match &e.kind {
            E::Local(..) if is_v(e) => self.uses += 1,
            E::Field { base, .. } if is_v(base) => self.reads += 1,
            E::Closure(_) => self.closures = true,
            _ => {}
        }
        self.quiet &= self.c.quiet(e);
    }
}

/// The two parts of a tuple's checked view (`tuple_assertion`): the match that converts its
/// elements, each in a statement, and the view. Past the temporary an unnamed tuple is held in.
fn parts(e: &Expr) -> Option<(&Expr, &Expr)> {
    let E::Block(b) = &e.kind else {
        return None;
    };
    let value = b.value.as_deref()?;
    match &b.stmts[..] {
        [Stmt {
            kind: S::Let { init: Some(_), .. },
            ..
        }] => parts(value),
        [Stmt {
            kind: S::Expr(checks),
            ..
        }] => Some((checks, value)),
        _ => None,
    }
}

/// Is `e` such a view, of a tuple in generic code without tuples in it (their views stay one with
/// them)?
fn is_view(cx: &Ctx, e: &Expr) -> bool {
    let Some((checks, view)) = parts(e) else {
        return false;
    };
    let E::Match { scrutinee, arms } = &checks.kind else {
        return false;
    };
    let any_to = matches!(
        &view.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            ..
        }
    );
    let [arm] = &arms[..] else {
        return false;
    };
    let (PatKind::Tuple(ps), E::Block(b)) = (&arm.pat.kind, &arm.body.kind) else {
        return false;
    };
    let flat = |t: TyId| match cx.ty.kind(t) {
        TyKind::Tuple(ts) => !ts
            .iter()
            .any(|&t| matches!(cx.ty.kind(t), TyKind::Tuple(_))),
        _ => false,
    };
    any_to
        && b.value.is_none()
        && b.stmts.len() == ps.len()
        && b.stmts.iter().all(|s| matches!(s.kind, S::Expr(_)))
        && (flat(scrutinee.ty) && flat(e.ty))
        && (cx.has_type_params(scrutinee.ty) || cx.has_type_params(e.ty))
}

/// Does `p` only name elements of a tuple?
fn takes_elements(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Tuple(ps) => {
            (ps.iter()).all(|p| matches!(p.kind, PatKind::Binding(..) | PatKind::Wildcard))
        }
        _ => false,
    }
}

/// Makes the view `e` ([`is_view`]) the tuple of its converted elements.
fn to_copy(e: &mut Expr) {
    let ty = e.ty;
    let E::Block(b) = &mut e.kind else {
        return;
    };
    if let Some(S::Let { .. }) = b.stmts.first().map(|s| &s.kind) {
        if let Some(v) = &mut b.value {
            to_copy(v);
        }
        return;
    }
    let Some(Stmt {
        kind: S::Expr(mut checks),
        ..
    }) = b.stmts.pop()
    else {
        return;
    };
    if let E::Match { arms, .. } = &mut checks.kind {
        for arm in arms {
            if let E::Block(b) = &mut arm.body.kind {
                let elems = (b.stmts.drain(..))
                    .filter_map(|s| match s.kind {
                        S::Expr(e) => Some(e),
                        _ => None,
                    })
                    .collect();
                arm.body.kind = E::Tuple(elems);
                arm.body.ty = ty;
            }
        }
    }
    checks.ty = ty;
    *e = checks;
}
