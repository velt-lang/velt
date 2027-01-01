//! What a constructor writes after others may see its object. `this.f = v` in a constructor is
//! the field's first value, which `Cx::field_written` (replaceable.rs) leaves out: it holds as long
//! as only the constructor knows the object. Once `this` is given away (`all.push(this)`, a method
//! called on it, a closure keeping it, a base constructor that does so), a name may refer to the
//! field (`for (const { name } of all) this.name = v`), and the next `this.f = v` replaces what it
//! refers to.
//!
//! A field's initializer that uses `this` is a method the constructor calls (velt_sema
//! `init_this`). One that gives it away (`onClick = () => this.count++`) does so before the fields
//! after it and the constructor's body are written, and before its own field is: that one's value
//! may refer to the object.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, Callee, DefId, ExprKind as K, StmtKind as S, TyId, TyKind};

use super::frame_envs::children;
use super::replaceable::{ctor_this, Scan};
use super::Cx;

/// The fields constructors write late (module docs), told apart as `FieldWrites` does.
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct LateWrites {
    classes: FxHashSet<(DefId, String)>,
    names: FxHashSet<String>,
    /// The fields of classes whose initializer runs when `this` was given away, or gives it away:
    /// no name refers to an earlier value, but the value may be younger than the object.
    inits: FxHashSet<(DefId, String)>,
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

impl Walk {
    fn of(this: hir::LocalId, known: bool, inside: Vec<DefId>) -> Self {
        Walk {
            this,
            known,
            found: Scan::default(),
            inside,
        }
    }
}

impl<'h> Cx<'h> {
    /// Does some code write field `index` of a value of type `base` once others may see the
    /// value: `field_written`, or a constructor late?
    pub(super) fn field_rewritten(&mut self, base: TyId, index: u32) -> bool {
        crate::lower::record::answer("field_rewritten", (base, index), |_| {
            self.find_field_rewritten(base, index)
        })
    }

    /// [`Self::field_rewritten`] with a value: a move out of the field leaves it none.
    pub(super) fn field_given_late(&mut self, base: TyId, index: u32) -> bool {
        crate::lower::record::answer("field_given_late", (base, index), |_| {
            self.field_assigned(base, index)
                || self.written_late(base, index)
                || self.initialized_late(base, index)
        })
    }

    fn find_field_rewritten(&mut self, base: TyId, index: u32) -> bool {
        self.field_written(base, index)
            || self.written_late(base, index)
            || self.initialized_late(base, index)
    }

    /// Does a constructor write field `index` of a value of type `base` late? Asked after
    /// `field_written`.
    pub(super) fn written_late(&mut self, base: TyId, index: u32) -> bool {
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

    /// Is the value that the initializer of field `index` of class type `base` gives possibly younger
    /// than the object (`LateWrites::inits`)?
    fn initialized_late(&mut self, base: TyId, index: u32) -> bool {
        let Some(w) = self.field_writes.clone() else {
            return true;
        };
        let TyKind::Adt(d, _) = self.kind(base) else {
            return false;
        };
        (self.field_root(d, index))
            .is_none_or(|(root, name)| w.late.inits.contains(&(root, name.to_string())))
    }

    /// Add the fields that initializers of class `d` write late to `out`.
    pub(super) fn scan_late_inits(&mut self, d: DefId, a: &'h hir::AdtDef, out: &mut LateWrites) {
        if a.kind != AdtKind::Class || !self.inits_give_this(d) {
            return;
        }
        let mut known = false;
        let mut late = vec![];
        for (i, f) in a.fields.iter().enumerate() {
            if let Some(e) = &f.default {
                known |= self.init_gives_this(e);
                if known {
                    late.push(i as u32);
                }
            }
        }
        // An inherited field's own initializer in a subclass: which of them run first isn't asked.
        late.extend(a.inherited_inits.iter().map(|i| i.field));
        for i in late {
            if let Some((root, name)) = self.field_root(d, i) {
                out.inits.insert((root, name.to_string()));
            }
        }
    }

    /// Does an initializer of a field of class `d` or its base classes give `this` away?
    fn inits_give_this(&mut self, d: DefId) -> bool {
        let mut at = Some(d);
        while let Some(d) = at {
            let a = self.adt_def(d);
            let inherited = a.inherited_inits.iter().map(|i| &i.init);
            let mut all = (a.fields.iter())
                .filter_map(|f| f.default.as_ref())
                .chain(inherited);
            if all.any(|e| self.init_gives_this(e)) {
                return true;
            }
            at = match a.base.map(|t| self.raw_kind(t)) {
                Some(TyKind::Adt(b, _)) => Some(*b),
                _ => None,
            };
        }
        false
    }

    /// Does initializer `e` give the object it is for away?
    fn init_gives_this(&mut self, e: &hir::Expr) -> bool {
        if let K::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        {
            let hir = self.hir;
            if let ([_], hir::Def::Fn(f)) = (&args[..], hir.def(*d)) {
                if velt_sema::is_init_method(&f.name) {
                    return (f.params.first()).is_none_or(|this| {
                        let mut w = Walk::of(this.local, false, vec![]);
                        self.late_block(&f.body.block, &mut w);
                        w.known
                    });
                }
            }
        }
        let mut gives = false;
        children(e, &mut |x| gives |= self.init_gives_this(x));
        gives
    }

    /// Add what constructor `f` writes late to `out`.
    pub(super) fn scan_late_writes(&mut self, f: &'h hir::FnDef, out: &mut LateWrites) {
        let Some(this) = ctor_this(f) else {
            return;
        };
        let known = (f.self_ty.map(|t| self.raw_kind(t)))
            .and_then(|k| match k {
                TyKind::Adt(d, _) => Some(*d),
                _ => None,
            })
            .is_some_and(|d| self.inits_give_this(d));
        let mut w = Walk::of(this, known, vec![]);
        self.late_block(&f.body.block, &mut w);
        let (classes, names) = w.found.fields();
        out.classes.extend(classes);
        out.names.extend(names);
    }

    /// Does making an object of class `d` give it away before it is done: its constructor, a base's, or
    /// a field's first value?
    pub(in crate::lower) fn construction_gives_this(&mut self, d: DefId) -> bool {
        crate::lower::record::answer("construction_gives_this", d, |_| {
            if self.inits_give_this(d) {
                return true;
            }
            let mut at = Some(d);
            while let Some(c) = at {
                let a = self.adt_def(c);
                if let Some(ctor) = a.ctor {
                    return self.gives_this_away(ctor, &[]);
                }
                at = match a.base.map(|t| self.raw_kind(t)) {
                    Some(TyKind::Adt(b, _)) => Some(*b),
                    _ => None,
                };
            }
            false
        })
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
        let inside = inside.iter().copied().chain([def]).collect();
        let mut w = Walk::of(this, false, inside);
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
            S::LetPat { init, .. } => self.late_expr(init, w),
            S::Expr(init) | S::Return(Some(init)) => self.late_expr(init, w),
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
