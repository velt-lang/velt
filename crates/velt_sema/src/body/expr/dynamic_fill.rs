//! Which conversions of a dynamic value to an object type lowering may make member by member
//! (velt_vir `any_object_fill.rs`): an object type with optional or literal-typed fields, or
//! fields an object literal's own field types may differ from (`any`, `unknown` and `object`,
//! options and unions: `{ reason: 1 }` held as `unknown`, then converted to an interface with
//! `reason: unknown`, #2554; tuples and arrays of such types; `never`, which no value is, #3121),
//! and a function with properties (`#call` first), built from the members of a value of another
//! type, which lowering reads through `any`.

use velt_common::Span;

use crate::body::places::set_place_mode;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, Intrinsic, TyId, TyKind, UseMode};

impl Ctx<'_> {
    /// Is an object of another type converted to object type `t` member by member, for the fields of `t`
    /// (module docs)? A cast of one to any other is a view, or stops.
    pub(crate) fn filled_by_members(&mut self, t: TyId) -> bool {
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return false;
        };
        let fields = self.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
        let fill = fields.iter().any(|f| {
            // No value is a `never` (#3121): an object never has the type exactly. At its type
            // arguments: `Box<never>` of `interface Box<T> { v: T }`.
            let never = self.subst(f.ty, &args) == self.ty.never;
            never
                || f.optional
                || f.name == "#call"
                || self.lit_value(f.declared).is_some()
                || self.dynamic(f.ty).is_some()
                || self.ty.opt_payload(f.ty).is_some()
                || self.union_def(f.ty).is_some()
        });
        // An `{}` has none, but may keep the value's keys (`crate::extra_keys`).
        let anon = (self.adt(d)).is_some_and(|a| a.kind == hir::AdtKind::Anon);
        fill || fields.is_empty() && anon
    }
}

impl FnCx<'_, '_> {
    /// Note that `exp`, the target of a conversion of a dynamic value, may be built from the
    /// members of a value of another type: lowering then has the member slots.
    pub(super) fn note_object_fill(&mut self, exp: TyId) {
        let TyKind::Adt(d, args) = self.cx.ty.kind(exp).clone() else {
            return;
        };
        let fields = self.cx.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
        if self.cx.filled_by_members(exp) {
            self.cx.fills_early.members_asked |= !self.cx.modules[self.module].is_std;
            self.cx.note_dyn_members(self.body_def);
        } else if fields.iter().any(|f| self.array_of_wider(f.ty)) {
            self.note_wider_fill(vec![exp]);
        } else if !self.cx.modules[self.module].is_std
            && fields.iter().any(|f| {
                let t = self.cx.subst(f.ty, &args);
                self.made_otherwise(t, 0)
            })
        {
            let wider = self.cx.object_impls.views.fills_wider;
            self.note_wider_fill(vec![exp]);
            self.cx.object_impls.views.fills_wider = wider;
        }
    }

    /// [`Self::note_object_fill`] of a dynamic value given as `exp` without a cast, in the program's
    /// own code: of any object type, or one `exp` holds as an option or a member of a union, as the
    /// object may have more fields than the type. A cast of such an object is a view, or stops.
    pub(super) fn note_given_fill(&mut self, exp: TyId) {
        if self.cx.modules[self.module].is_std {
            return;
        }
        let core = self.cx.present(exp);
        let mut types = self.cx.union_members(core).unwrap_or_default();
        types.push(core);
        types.retain(|&t| match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => {
                self.cx.is_object_type(t) && self.cx.adt(*d).is_some_and(|a| !a.fields.is_empty())
            }
            _ => false,
        });
        self.note_wider_fill(types);
    }

    /// Notes that an object with other fields may be converted to `types`: not where the program
    /// could tell the copy from an object that can't be a view (`Ctx::fills_stopped`).
    fn note_wider_fill(&mut self, types: Vec<TyId>) {
        if self.cx.object_impls.views.no_fills || types.is_empty() {
            return;
        }
        self.cx.object_impls.views.fills.extend(types);
        self.cx.object_impls.views.fills_wider = true;
        match self.cx.modules[self.module].is_std {
            true => self.cx.note_dyn_members(self.body_def),
            // Taken back where such a conversion stops (`view_refusal/early_fills.rs`).
            false => self.cx.give_dyn_members(),
        }
    }

    /// Is `t` a type whose value an object literal under `any` makes with another type: a sized
    /// number (`f32`, `i32`: a literal's numbers are `number`s), an array or a record of them
    /// (`{ places: [1.5] }` holds a `number[]`), an object type with such a field, or an
    /// [`Self::array_of_wider`]?
    fn made_otherwise(&mut self, t: TyId, depth: u32) -> bool {
        if self.array_of_wider(t) {
            return true;
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::Int(_) => true,
            TyKind::Float(_) => t != self.cx.ty.f64,
            TyKind::Array(e) => self.made_otherwise(e, depth),
            TyKind::Adt(d, args) if depth < 8 && self.cx.is_object_type(t) => {
                let fields = self.cx.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
                fields.iter().any(|f| {
                    let t = self.cx.subst(f.ty, &args);
                    self.made_otherwise(t, depth + 1)
                })
            }
            _ => false,
        }
    }

    /// Is `t` a tuple, or an array whose elements an array literal's own may differ from: an
    /// object type (`{ n: number }[]` of a literal whose objects have more fields), a union, an
    /// option or a dynamic type?
    fn array_of_wider(&self, t: TyId) -> bool {
        match *self.cx.ty.kind(t) {
            TyKind::Tuple(_) => true,
            TyKind::Array(e) => {
                self.cx.is_object_type(e)
                    || self.cx.dynamic(e).is_some()
                    || self.cx.ty.opt_payload(e).is_some()
                    || self.cx.union_def(e).is_some()
                    || self.array_of_wider(e)
            }
            _ => false,
        }
    }
}

impl FnCx<'_, '_> {
    /// `obj.name` of a member of type `never` (#3121): an object converted from `any` has one
    /// with no value in it (velt_vir `any_object_fill.rs`), and no local may hold a `never`, so
    /// the read stops with a `TypeError` once `obj` is evaluated, as a failed cast does.
    pub(super) fn never_field_read(
        &mut self,
        mut obj: hir::Expr,
        name: &str,
        span: Span,
    ) -> hir::Expr {
        set_place_mode(&mut obj, UseMode::Borrow);
        let on = self.cx.display(obj.ty);
        let msg = format!("TypeError: `{name}` of a `{on}` is `never`: no value is one to read");
        let m = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        let panic = self.intrinsic(Intrinsic::Panic, vec![m], never, span);
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(obj),
                span,
            }],
            value: Some(Box::new(panic)),
            span,
        };
        self.mk(hir::ExprKind::Block(block), never, span)
    }
}
