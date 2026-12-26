//! What a constructor writes after others may see its object. `this.f = v` in a constructor is
//! the field's first value, which `Cx::field_written` (replaceable.rs) leaves out: it holds as long
//! as only the constructor knows the object. Once `this` is given away (`all.push(this)`, a method
//! called on it, a closure keeping it, a base constructor that does so), a name may refer to the
//! field (`for (const { name } of all) this.name = v`), and the next `this.f = v` replaces what it
//! refers to.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, Callee, DefId, ExprKind as K, StmtKind as S, TyId, TyKind};

use super::frame_envs::children;
use super::kept::About;
use super::replaceable::{ctor_this, Scan};
use super::Cx;

/// The fields constructors write late (module docs), told apart as `FieldWrites` does.
#[derive(Default, PartialEq, Eq)]
pub(super) struct LateWrites {
    classes: FxHashSet<(DefId, String)>,
    names: FxHashSet<String>,
}

/// A walk of a constructor's body in the order it runs.
struct Walk {
    this: hir::LocalId,
    /// `this` may be known to others.
    known: bool,
    found: Scan,
    /// The base constructors being walked (they call no derived one, but a program with errors
    /// may).
    inside: Vec<DefId>,
}

impl<'h> Cx<'h> {
    /// Does some code write field `index` of a value of type `base` once others may see the
    /// value: `field_written`, or a constructor late?
    pub(super) fn field_rewritten(&mut self, base: TyId, index: u32) -> bool {
        crate::lower::record::answer("field_rewritten", (base, index), || {
            self.find_field_rewritten(base, index)
        })
    }

    fn find_field_rewritten(&mut self, base: TyId, index: u32) -> bool {
        self.field_written(base, index) || self.written_late(base, index)
    }

    /// Does a constructor write field `index` of a value of type `base` late? Asked after
    /// `field_written`.
    pub(super) fn written_late(&mut self, base: TyId, index: u32) -> bool {
        let written = self.find_written_late(base, index);
        self.note_answer(About::Late(base, index), written.into());
        written
    }

    pub(super) fn find_written_late(&mut self, base: TyId, index: u32) -> bool {
        let Some(w) = self.field_writes.clone() else {
            return true;
        };
        let TyKind::Adt(d, _) = self.kind(base) else {
            return false;
        };
        let Some((root, name)) = self.field_root(d, index) else {
            return true;
        };
        match self.hir.def(d) {
            hir::Def::Adt(a) if a.kind == AdtKind::Class => {
                w.late.classes.contains(&(root, name.to_string()))
            }
            _ => w.late.names.contains(name),
        }
    }

    /// Add what constructor `f` writes late to `out`.
    pub(super) fn scan_late_writes(&mut self, f: &'h hir::FnDef, out: &mut LateWrites) {
        let Some(this) = ctor_this(f) else {
            return;
        };
        let mut w = Walk {
            this,
            known: false,
            found: Scan::default(),
            inside: vec![],
        };
        self.late_block(&f.body.block, &mut w);
        let (classes, names) = w.found.fields();
        out.classes.extend(classes);
        out.names.extend(names);
    }

    /// Does constructor `def` give its `this` away?
    fn gives_this_away(&mut self, def: DefId, inside: &[DefId]) -> bool {
        let hir = self.hir;
        let hir::Def::Fn(f) = hir.def(def) else {
            return true;
        };
        let Some(this) = ctor_this(f).filter(|_| !inside.contains(&def)) else {
            return true;
        };
        let mut w = Walk {
            this,
            known: false,
            found: Scan::default(),
            inside: inside.iter().copied().chain([def]).collect(),
        };
        self.late_block(&f.body.block, &mut w);
        w.known
    }

    fn late_block(&mut self, b: &hir::Block, w: &mut Walk) {
        for s in &b.stmts {
            self.late_stmt(s, w);
        }
        if let Some(e) = &b.value {
            self.late_expr(e, w);
        }
    }

    fn late_stmt(&mut self, s: &hir::Stmt, w: &mut Walk) {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| self.late_expr(e, w)),
            S::LetPat { init, .. } | S::Expr(init) | S::Return(Some(init)) => {
                self.late_expr(init, w)
            }
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.late_expr(cond, w);
                self.late_block(then, w);
                els.iter().for_each(|b| self.late_block(b, w));
            }
            // Twice: a later iteration runs after the whole body.
            S::While {
                cond, body, step, ..
            } => {
                for _ in 0..2 {
                    self.late_expr(cond, w);
                    self.late_block(body, w);
                    step.iter().for_each(|e| self.late_expr(e, w));
                }
            }
            S::ForOf { iter, body, .. } => {
                self.late_expr(iter, w);
                for _ in 0..2 {
                    self.late_block(body, w);
                }
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.late_block(body, w);
                catch.iter().for_each(|(_, b)| self.late_block(b, w));
                finally.iter().for_each(|b| self.late_block(b, w));
            }
            S::Block(b) => self.late_block(b, w),
        }
    }

    fn late_expr(&mut self, e: &hir::Expr, w: &mut Walk) {
        match &e.kind {
            K::Local(l, _) if *l == w.this => w.known = true,
            K::Closure(d) => {
                let f = self.fn_def(*d);
                w.known |= f.captures.iter().any(|c| c.outer == w.this);
            }
            K::Block(b) => self.late_block(b, w),
            K::Assign { place, value } | K::CompoundAssign { place, value, .. } => {
                self.late_expr(value, w);
                self.late_place(place, w);
            }
            K::Field { base, .. } if matches!(base.kind, K::Local(l, _) if l == w.this) => {}
            // `super(..)`.
            K::Call {
                callee: Callee::Def(d, _),
                args,
            } if args.first().is_some_and(|a| is_this(a, w.this)) && self.is_ctor(*d) => {
                args[1..].iter().for_each(|a| self.late_expr(a, w));
                w.known |= self.gives_this_away(*d, &w.inside.clone());
            }
            _ => children(e, &mut |x| self.late_expr(x, w)),
        }
    }

    /// An assignment's target.
    fn late_place(&mut self, p: &hir::Expr, w: &mut Walk) {
        match &p.kind {
            K::Field { base, index, .. } if is_this(base, w.this) => {
                if w.known {
                    self.mark_field(base.ty, *index, &mut w.found);
                }
            }
            K::Field { base, .. } | K::Downcast(base) | K::Upcast(base) => self.late_place(base, w),
            K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } => {
                self.late_place(base, w)
            }
            K::Index { base, index, .. } => {
                self.late_place(base, w);
                self.late_expr(index, w);
            }
            _ => self.late_expr(p, w),
        }
    }

    fn is_ctor(&self, d: DefId) -> bool {
        matches!(self.hir.def(d), hir::Def::Fn(f) if ctor_this(f).is_some())
    }
}

/// Is `e` the constructor's own `this` (as its base class: `super(..)`'s first argument)?
fn is_this(e: &hir::Expr, this: hir::LocalId) -> bool {
    match &e.kind {
        K::Local(l, _) => *l == this,
        K::Upcast(x) => is_this(x, this),
        _ => false,
    }
}
