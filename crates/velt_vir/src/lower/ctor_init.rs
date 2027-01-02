//! Field initializers run in JavaScript's order: a class's own initializers run once its base
//! class is constructed, before the rest of its constructor body. For `new D()` with
//! `class D extends B`: B's initializers, B's constructor body, D's initializers, D's
//! constructor body.
//!
//! Each constructor runs the initializers of its class and of the classes between it and the
//! class declaring the base constructor it calls: right after `super(...)` returns. When no
//! ancestor has a constructor, a derived class's constructor runs all of them right after its
//! `super();` statement (statements before it run first), a base class's on entry. `new C()` calls C's constructor (possibly inherited)
//! and then runs the initializers of the classes below the one declaring it.
//!
//! Those run inline at the `new`, unless the `new` is itself inside the inlined initializers of
//! the same class (initializers that construct each other in a cycle): that one calls an
//! out-of-line initializer function (`Work::Init`), so lowering terminates and ordinary
//! classes compile as before.

use velt_sema::hir::{self, DefId, LocalId, TyId, TyKind};

use super::flags::FlagScan;
use super::{ice, Cx, FnLower, ScopeKind, Work};
use crate::vir::{self, Function, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The concrete class type when `def` is that class's own constructor.
    pub(super) fn ctor_class(&mut self, def: DefId, f: &hir::FnDef) -> Option<TyId> {
        let ty = self.sub(f.self_ty?);
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        match self.cx.hir.def(d) {
            hir::Def::Adt(a) if a.ctor == Some(def) => Some(ty),
            _ => None,
        }
    }

    /// Is `p` the `this` of the constructor being lowered: a new object, which no proxy stands in
    /// for (a constructor can't return another one)? can_throw/ says that its fields run no trap.
    pub(super) fn is_new_this(&self, p: &Place) -> bool {
        let this = self.info.first().and_then(|i| i.vir);
        self.ctor_self.is_some() && this == Some(p.local) && p.proj.is_empty()
    }

    /// `v`, the value of the class or object a field is read or written of, in a temporary; the
    /// constructor's `this` as it is, by which [`proxy_split`](Self::proxy_split) knows it.
    pub(super) fn object_ptr(&mut self, v: Operand) -> Operand {
        match &v {
            Operand::Copy(p) if self.is_new_this(p) => v,
            _ => self.rvalue_temp(Ty::Ptr, Rvalue::Use(v)),
        }
    }

    /// The constructor `super(...)` calls in a constructor of class `ty`, if any.
    fn base_ctor(&mut self, ty: TyId) -> Option<DefId> {
        let TyKind::Adt(d, args) = self.cx.kind(ty) else {
            return None;
        };
        let base = self.cx.adt_def(d).base?;
        let base = self.cx.subst(base, &args);
        match self.cx.kind(base) {
            TyKind::Adt(b, _) => self.cx.adt_def(b).ctor,
            _ => None,
        }
    }

    /// The class declaring constructor `ctor`.
    fn ctor_owner(&mut self, ctor: DefId) -> DefId {
        match self.cx.fn_def(ctor).self_ty.map(|t| self.cx.kind(t)) {
            Some(TyKind::Adt(d, _)) => d,
            _ => ice("constructor without a class `this`"),
        }
    }

    /// How many base classes class `d` has (`hir::FieldInit::depth`).
    fn class_depth(&mut self, d: DefId) -> u32 {
        let mut n = 0;
        let mut base = self.cx.adt_def(d).base;
        while let Some(b) = base {
            let TyKind::Adt(bd, _) = self.cx.kind(b) else {
                break;
            };
            n += 1;
            base = self.cx.adt_def(bd).base;
        }
        n
    }

    /// On entry to the constructor of a class without a base class: every field initializer of
    /// the class.
    pub(super) fn ctor_entry_inits(&mut self) {
        let Some(ty) = self.ctor_self else { return };
        if self.cx.bases_of(ty).is_empty() {
            let this = self.local_place(LocalId(0));
            self.init_fields(&this, ty, None, true);
        }
    }

    /// In the constructor of a derived class none of whose ancestors has a constructor: the
    /// index of its root-level `super();` statement (sema makes it `Lit(Unit)`), after which
    /// every field initializer runs. Statements before it (which cannot use `this`) run first,
    /// as in JavaScript.
    pub(super) fn unit_super_at(&mut self, f: &hir::FnDef) -> Option<usize> {
        let ty = self.ctor_self?;
        if self.cx.bases_of(ty).is_empty() || self.base_ctor(ty).is_some() {
            return None;
        }
        f.body.block.stmts.iter().position(|s| {
            matches!(&s.kind, hir::StmtKind::Expr(e) if matches!(e.kind, hir::ExprKind::Lit(hir::Lit::Unit)))
        })
    }

    /// After the `super();` of `unit_super_at`: every field initializer of the class (nothing
    /// has used the object yet).
    pub(super) fn unit_super_inits(&mut self) {
        let Some(ty) = self.ctor_self.filter(|_| !self.dead()) else {
            return;
        };
        let this = self.local_place(LocalId(0));
        self.push_scope(ScopeKind::Temps);
        self.init_fields(&this, ty, None, true);
        self.pop_scope();
    }

    /// After a call of `def`: when it is the `super(...)` call of the constructor being
    /// lowered, the initializers of the fields the base constructor did not initialize.
    pub(super) fn after_super_inits(&mut self, def: DefId) {
        let Some(ty) = self.ctor_self else { return };
        if self.base_ctor(ty) != Some(def) || self.dead() {
            return;
        }
        let this = self.local_place(LocalId(0));
        self.init_fields(&this, ty, Some(def), false);
    }

    /// Store the initializers of class `ty` (concrete) that do not run inside constructor
    /// `ctor` (none: all of them) into the object `obj` points to, each evaluated in the type
    /// context of the class declaring it (`declaring_classes`): those of the fields the class
    /// declaring `ctor` doesn't have, and the initializers classes below it give inherited
    /// fields (`hir::AdtDef::inherited_inits`),
    /// each where it is declared.
    ///
    /// `fresh`: nothing has run on the object yet (its fields are still zeroed), so the values
    /// are plainly stored. Otherwise a base constructor ran first and may have assigned these
    /// fields (through an overridden method): each initializer then replaces the field like
    /// `this.f = v` does, dropping the old value (a zeroed field drops as nothing). An
    /// inherited field's initializer always replaces it.
    pub(super) fn init_fields(&mut self, obj: &Place, ty: TyId, ctor: Option<DefId>, fresh: bool) {
        let TyKind::Adt(d, cargs) = self.cx.kind(ty) else {
            ice("field initializers of a non-class type")
        };
        let (from, below) = match ctor {
            Some(c) => {
                let owner = self.ctor_owner(c);
                let depth = self.class_depth(owner);
                (self.cx.adt_def(owner).fields.len(), depth + 1)
            }
            None => (0, 0),
        };
        if ctor.is_some() {
            self.class_order_after_base(obj, ty, from);
        }
        let adt = self.cx.adt_def(d);
        let ftys = self.cx.adt_field_tys(ty);
        let declaring = self.declaring_classes(ty);
        let saved = std::mem::replace(&mut self.targs, cargs);
        let mut inherited = (adt.inherited_inits.iter().enumerate())
            .filter(|(_, fi)| fi.depth >= below)
            .peekable();
        for i in from..=adt.fields.len() {
            while let Some((k, fi)) = inherited.next_if(|(_, fi)| fi.at as usize <= i) {
                // A class's list starts with its base classes' (`hir::AdtDef::inherited_inits`).
                let (b, args) = &declaring[fi.depth as usize];
                let init = &self.cx.adt_def(*b).inherited_inits[k].init;
                self.targs.clone_from(args);
                let f = fi.field as usize;
                self.init_field(obj, ty, f, init, ftys[f], false);
            }
            if i == adt.fields.len() {
                break;
            }
            // The base classes' fields are a prefix.
            let (b, args) = (declaring.iter())
                .find(|(b, _)| self.cx.adt_def(*b).fields.len() > i)
                .expect("ICE: a field no class declares");
            if let Some(def) = &self.cx.adt_def(*b).fields[i].default {
                self.targs.clone_from(args);
                self.init_field(obj, ty, i, def, ftys[i], fresh);
            }
        }
        self.targs = saved;
    }

    /// Class `ty` (concrete) and its base classes with their type args, the topmost first (at
    /// `hir::FieldInit::depth`). An initializer is lowered as the class declaring it has it, with
    /// that class's type args: a function in it is an instance for those, not for a subclass's.
    fn declaring_classes(&mut self, ty: TyId) -> Vec<(DefId, Vec<TyId>)> {
        let classes = self.cx.self_and_bases(ty);
        (classes.into_iter().rev())
            .filter_map(|c| match self.cx.kind(c) {
                TyKind::Adt(d, args) => Some((d, args)),
                _ => None,
            })
            .collect()
    }

    /// Store initializer `def` into field `i` of `obj` (`init_fields`).
    fn init_field(
        &mut self,
        obj: &Place,
        ty: TyId,
        i: usize,
        def: &hir::Expr,
        fty: TyId,
        fresh: bool,
    ) {
        let v = self.consume_detached(def, obj);
        let p = self.field_place(obj, ty, i as u32);
        if self.cx.weak_field(ty, i as u32).is_some() {
            // Its slot (weak_fields.rs); a fresh object's field holds 0, which gives up nothing.
            self.weak_store(p, v, fty);
            return;
        }
        if fresh || !self.cx.needs_drop(fty) {
            self.store(p, v);
        } else {
            // Store first, then drop the old value: its `dispose` may reach the object.
            let vt = self.cx.ty(fty);
            let old = self.copy_to_temp(Operand::Copy(p.clone()), vt);
            self.store(p, v);
            self.drop_glue(Place::local(old), fty);
        }
    }

    /// Field initializer `e`, checked outside any body, lowered here: its own temporaries (a
    /// `Record` literal's, numbered from 0) become locals after this body's, declared at their
    /// `let` (`init_locals`), instead of naming this body's locals with the same ids.
    /// One that uses `this` gets `obj`'s object as it (velt_sema `init_this`).
    fn consume_detached(&mut self, e: &hir::Expr, obj: &Place) -> Operand {
        // After those of a module constant's initializer too, which are declared one by one.
        let base = self.info.len().max(self.init_flagged.len()) as u32;
        let Some((e, n)) = velt_sema::rebase_detached_locals(e, base) else {
            return self.consume(e);
        };
        // Reserved now: a `new` inside `e` places its initializers' locals after these.
        let unit = self.cx.intern(TyKind::Unit);
        let end = (base + n) as usize;
        self.info.resize_with(end, || {
            super::LInfo::new(None, unit, false, false, super::LState::Uninit)
        });
        let this = velt_sema::init_this_of(&e, &|d| self.cx.fn_def(d).name.clone());
        if let Some((l, ty)) = this {
            let at = self.copy_to_temp(Operand::Copy(obj.clone()), Ty::Ptr);
            let ty = self.sub(ty);
            self.info[l.0 as usize] =
                super::LInfo::new(Some(at), ty, false, false, super::LState::Init);
        }
        let flagged = FlagScan::flagged_in(self.cx.hir, &e, end);
        let outer = self.init_locals.replace(base);
        let outer_flagged = std::mem::replace(&mut self.init_flagged, flagged);
        let v = self.consume(&e);
        self.init_locals = outer;
        self.init_flagged = outer_flagged;
        v
    }

    /// The initializers `new` runs for class `ty` (concrete) after its constructor `ctor`:
    /// inline, or through the out-of-line initializer when they are already being inlined here.
    pub(super) fn new_inits(&mut self, obj: &Place, ty: TyId, ctor: Option<DefId>) {
        if !self.init_stack.contains(&ty) {
            self.init_stack.push(ty);
            self.init_fields(obj, ty, ctor, false);
            self.init_stack.pop();
            return;
        }
        // The out-of-line initializer throws what may be thrown here: the initializers ran
        // inline in this same context when sema checked them.
        let err = self.handler_error_ty();
        let f = self.cx.func_direct(Work::Init(ty, err), self.mode);
        let unit = self.cx.intern(TyKind::Unit);
        let argv = vec![Operand::Copy(obj.clone())];
        self.finish_call(vir::Callee::Func(f), argv, unit, err);
    }

    /// The error type an error thrown here is converted to: the innermost `try`'s, else the
    /// function's.
    fn handler_error_ty(&self) -> Option<TyId> {
        let try_ty = self.scopes.iter().rev().find_map(|s| match s.kind {
            ScopeKind::Try { ty, .. } => Some(ty),
            _ => None,
        });
        try_ty.or(self.throws)
    }

    /// `Work::Init(ty, err)`: `(this: ptr [, out: ptr])` running the initializers `new` runs
    /// for class `ty` after its constructor, throwing `err`.
    pub(super) fn build_init(cx: &mut Cx<'_>, ty: TyId, err: Option<TyId>) -> Function {
        let unit = cx.intern(TyKind::Unit);
        let ctor = match cx.kind(ty) {
            TyKind::Adt(d, _) => cx.adt_def(d).ctor,
            _ => ice("initializer of a non-class type"),
        };
        let mut lw = FnLower::bare(cx, vec![]);
        let this = lw.new_local(Ty::Ptr, Some("this".into()));
        let mut params = vec![Ty::Ptr];
        lw.ret_ty = Some(unit);
        lw.throws = err;
        let abi = lw.cx.ret_abi(unit, err);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
            lw.out_ptr = Some(lw.new_local(Ty::Ptr, Some("ret.out".into())));
        }
        lw.init_stack.push(ty);
        lw.push_scope(ScopeKind::Block);
        lw.init_fields(&Place::local(this), ty, ctor, false);
        lw.emit_return(None);
        lw.pop_scope();
        let tag = err.map_or(String::new(), |e| {
            format!("E{}_", lw.cx.number_of(super::program::Numbered::Type, e.0))
        });
        let sym = format!("_Ginit_{tag}{}", lw.cx.type_symbol(ty));
        let attrs = lw.cx.sized_out(params.len(), abi.out);
        let mut init = lw.finish(sym, params, abi.ret);
        init.param_attrs = attrs;
        init
    }
}
