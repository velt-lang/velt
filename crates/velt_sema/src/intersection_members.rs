//! Members of intersections that a type parameter keeps from being reduced to one object type
//! (#350, #1304), as TypeScript has them:
//!
//! - a field that is a type parameter in one part (`{ a: D } & { a: X }`) is `D` when `D`'s
//!   constraint already is an `X`, else the deferred `D & X` ([`Ctx::meet_param`]);
//! - two function types are overloads; when one takes every argument the other does, a call
//!   through either is a call of that one ([`Ctx::takes_all_of`]);
//! - in a generic body, a member of a part that is an object type (`s.$set(v)` for
//!   `s: T & { $set: (v: T) => void }`) is read, written and called through the getter and
//!   setter slots of an interface made of that part ([`Ctx::part_field`]), as `t.x` is for a
//!   `T extends I`. Each object type such an intersection reduces to implements it
//!   ([`Ctx::link_part_ifaces`]), so a read shares the field's value and a write changes the
//!   object itself. One that holds the member as another type implements it where an access
//!   reaches it (`crate::part_access`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FieldInfo, Generics, IfaceInfo};
use crate::hir::{DefId, ImplDef, TyId, TyKind, TyOp};
use crate::iface_writes::SetterSrc;

/// The interfaces made of intersections' object parts (`Ctx::part_field`).
#[derive(Clone, Default)]
pub(crate) struct PartIfaces {
    /// Per part, as written over its own type parameters: the interface and those parameters
    /// (the interface's arguments, in its parameter order).
    by_part: FxHashMap<TyId, (DefId, Vec<u32>)>,
    /// Per interface, its part over the interface's parameters.
    parts: FxHashMap<DefId, TyId>,
    /// (interface, object type def) pairs implemented.
    linked: FxHashSet<(DefId, DefId)>,
    /// (interface, class instance brand def) pairs implemented by the brand's class
    /// (`crate::intersection_class_parts`).
    pub(crate) linked_brands: FxHashSet<(DefId, DefId)>,
    /// (implementation, field index) whose object can't take what the part's type allows: a
    /// write is an error (`crate::part_access`).
    pub(crate) unwritable: FxHashSet<(u32, usize)>,
    /// The implementation found or made for (type, interface, interface arguments);
    /// `None`: an interface value's own table (`Ctx::part_impl`).
    pub(crate) impls: FxHashMap<(TyId, DefId, Vec<TyId>), Option<u32>>,
    /// The fields of interfaces written through the interface values that type arguments are.
    pub(crate) through_values: FxHashSet<(DefId, usize)>,
}

impl PartIfaces {
    /// Is `iface` made of an intersection's part?
    pub(crate) fn holds(&self, iface: DefId) -> bool {
        self.parts.contains_key(&iface)
    }
}

/// A member of an intersection's object part, read through its interface's slots.
pub(crate) struct PartField {
    pub iface: DefId,
    pub args: Vec<TyId>,
    pub index: usize,
    pub ty: TyId,
    pub readonly: bool,
}

impl Ctx<'_> {
    /// A field that is a type parameter in one part (`{ a: D } & { a: X }`), as TypeScript
    /// intersects it: `D` itself when `D`'s constraint already is an `X` (`D extends string`
    /// with `X = string`), else, when `X` is an object type or a type parameter, the deferred
    /// `D & X`, reduced once `D` is known.
    pub(crate) fn meet_param(&mut self, a: TyId, b: TyId, module: usize) -> Option<TyId> {
        let param = |cx: &Self, t: TyId| match cx.ty.kind(t) {
            TyKind::Param(n) => Some(*n),
            _ => None,
        };
        let (n, other) = match (param(self, a), param(self, b)) {
            (Some(n), _) => (n, b),
            (None, Some(n)) => (n, a),
            (None, None) => return None,
        };
        let p = self.ty.param(n);
        if let Some(c) = self.constraint_of(n) {
            let members = self.union_members(c).unwrap_or_else(|| vec![c]);
            let within = |cx: &mut Self, m: TyId| {
                m == other || cx.lit_value(m).is_some_and(|v| cx.lit_base(&v) == other)
            };
            if members.iter().all(|&m| within(self, m)) {
                return Some(p);
            }
        }
        if !(self.is_object_type(other) || self.deferred_part(other)) {
            return None;
        }
        let op = self.ty.intern(TyKind::Op(TyOp::Intersect, vec![a, b]));
        self.type_level.op_modules.entry(op).or_insert(module);
        Some(op)
    }

    /// Are `wide` and `narrow` function types with the same result, where each of `wide`'s
    /// parameters is `narrow`'s or an object type with a subset of its fields?
    pub(crate) fn takes_all_of(&mut self, wide: TyId, narrow: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: pw,
                ret: rw,
                throws: tw,
                rest: xw,
            },
            TyKind::FnPtr {
                params: pn,
                ret: rn,
                throws: tn,
                rest: xn,
            },
        ) = (self.ty.kind(wide).clone(), self.ty.kind(narrow).clone())
        else {
            return false;
        };
        // A written signature's error set may still be a variable (`throws::vars`): the same
        // but for it is the same.
        if pw.len() != pn.len() || rw != rn || xw != xn || !self.same_ty(tw, tn) {
            return false;
        }
        pw.iter().zip(&pn).all(|(&w, &n)| {
            // A parameter of type `any` takes whatever the other takes.
            if w == n || self.dynamic(w) == Some(crate::any::Dynamic::Any) {
                return true;
            }
            if !(self.is_object_type(w) && self.is_object_type(n)) {
                return false;
            }
            let have = self.public_fields(n);
            self.public_fields(w).iter().all(|f| {
                have.iter()
                    .any(|g| g.name == f.name && g.ty == f.ty && (f.optional || !g.optional))
            })
        })
    }

    /// Is `b`, a type parameter's bound, a function type the parameter is taken to be exactly
    /// (`F extends (x: number) => number`; issue #1212): no type parameters, no rest parameter
    /// and nothing dynamic, unlike the "any function" bound `(...args: any[]) => any`, under
    /// which a parameter keeps the argument's own function type.
    pub(crate) fn exact_fn_bound(&self, b: TyId) -> bool {
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.ty.kind(b)
        else {
            return false;
        };
        // A void bound allows a value too. Keep the actual function type so that
        // a call whose result goes into an `any` can still get that value.
        *ret != self.ty.unit
            && !*rest
            && !self.has_type_params(b)
            && params
                .iter()
                .chain(std::iter::once(ret))
                .all(|&t| self.dynamic(t).is_none())
    }

    /// The constraint (`T extends string`) of type parameter `n` of the function being checked.
    pub(crate) fn constraint_of(&self, n: u32) -> Option<TyId> {
        // In a generic closure, whose own type parameters follow its function's
        // (`body::expr::generic_values`).
        if let Some(cs) = &self.closure_constraints {
            return cs.get(n as usize).copied().flatten();
        }
        let d = *self.checking.last()?;
        let f = self.try_fn(d)?;
        f.generics.constraints.get(n as usize).copied().flatten()
    }

    /// Is every value of bound `b` a string: `string`, string literal types and unions of them,
    /// or a deferred alias whose body is an intersection with `string` (`… & string`)?
    pub(crate) fn string_bound(&mut self, b: TyId) -> bool {
        use velt_syntax::ast::TypeExprKind as K;
        match self.ty.kind(b) {
            TyKind::Str | TyKind::Literal(crate::hir::LitValue::Str(_)) => true,
            TyKind::Op(crate::hir::TyOp::Alias(a), _) => {
                let body = &self.aliases[*a as usize].decl.ty.kind;
                matches!(body, K::Intersection(parts) if parts.iter().any(|p| matches!(&p.kind,
                    K::Named { path, args } if args.is_empty() && path.len() == 1 && path[0].name == "string")))
            }
            _ => match self.union_members(b) {
                Some(ms) => ms.into_iter().all(|m| self.string_bound(m)),
                None => false,
            },
        }
    }

    /// Is `t` a deferred intersection with a type parameter part whose other parts hold no
    /// deferred type (`T & { $set: (v: T) => void }`): an argument fixes `T` through it
    /// (`Ctx::match_ty`).
    pub(crate) fn intersection_pattern(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Op(TyOp::Intersect, parts) => {
                parts
                    .iter()
                    .any(|&p| matches!(self.ty.kind(p), TyKind::Param(_)))
                    && parts.iter().all(|&p| {
                        matches!(self.ty.kind(p), TyKind::Param(_)) || !self.mentions_op(p)
                    })
            }
            _ => false,
        }
    }

    /// Member `name` of `t`, an intersection with a part that is a type parameter, found in one
    /// of its object parts: the interface made of that part (its arguments are the type
    /// parameters the part mentions) and the field's index there.
    /// `bounds`: the types the bounds of its type parameter parts give the member. Of several
    /// parts that have it (`P & { x?: T } & { x: T }`), it has the intersection of their types.
    pub(crate) fn part_field(&mut self, t: TyId, name: &str, bounds: &[TyId]) -> Option<PartField> {
        let TyKind::Op(TyOp::Intersect, top) = self.ty.kind(t).clone() else {
            return None;
        };
        // A nested intersection's parts are parts of this one (`Signal<U & { a } & object>`).
        fn flatten(cx: &Ctx, ps: &[TyId], out: &mut Vec<TyId>, depth: u32) {
            for &p in ps {
                match cx.ty.kind(p) {
                    TyKind::Op(TyOp::Intersect, inner) if depth < 8 => {
                        flatten(cx, inner, out, depth + 1)
                    }
                    _ => out.push(p),
                }
            }
        }
        let mut parts = vec![];
        flatten(self, &top, &mut parts, 0);
        if !parts.iter().any(|&p| self.deferred_part(p)) {
            return None;
        }
        let mut found: Vec<(TyId, usize, ShapeField, TyId)> = vec![];
        for p in parts {
            if !self.is_object_type(p) {
                continue;
            }
            let fields = self.public_fields(p);
            if let Some(index) = fields.iter().position(|f| f.name == name) {
                let ty = self.read_ty(&fields[index]);
                found.push((p, index, fields[index].clone(), ty));
            }
        }
        let own = found.iter().map(|f| f.3);
        let mut tys = own.chain(bounds.iter().copied());
        let first = tys.next()?;
        let rest: Vec<TyId> = tys.collect();
        let mut ty = first;
        for t in rest {
            // Types with nothing in common: the first one, as before (no value has the type).
            match self.meet(ty, t, 0, 0) {
                Ok(m) => ty = m,
                Err(_) => {
                    ty = first;
                    break;
                }
            }
        }
        let readonly = !found.is_empty() && found.iter().all(|f| f.2.readonly);
        let (part, index) = match (found.iter()).find(|f| f.3 == ty && f.2.readonly == readonly) {
            Some(f) => (f.0, f.1),
            // No part gives the member that type: a part of the member alone does.
            None => {
                let field = ShapeField {
                    readonly,
                    ..ShapeField::plain(name, ty)
                };
                let module = self.type_level.op_modules.get(&t).copied().unwrap_or(0);
                (self.anon_type_with(&[field], module), 0)
            }
        };
        let (iface, params) = self.part_iface(part);
        Some(PartField {
            iface,
            args: params.iter().map(|&n| self.ty.param(n)).collect(),
            index,
            ty,
            readonly,
        })
    }

    /// The interface made of an intersection's part and its arguments, when `t` is its type.
    pub(crate) fn part_iface_args(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.ty.kind(t) {
            TyKind::Dyn(d, args) if self.part_ifaces.holds(*d) => Some((*d, args.clone())),
            _ => None,
        }
    }

    /// The interface with the fields of object type `part` (over the type parameters `part`
    /// mentions, which are its arguments), made once per part.
    fn part_iface(&mut self, part: TyId) -> (DefId, Vec<u32>) {
        if let Some(found) = self.part_ifaces.by_part.get(&part) {
            return found.clone();
        }
        let mut params: Vec<u32> = vec![];
        crate::types::collect_params(&self.ty, part, &mut params);
        let own: Vec<TyId> = (0..params.len() as u32).map(|i| self.ty.param(i)).collect();
        let renumber = |cx: &mut Self, t: TyId| {
            cx.ty.map(t, &mut |k| match k {
                TyKind::Param(i) => params.iter().position(|p| p == i).map(|j| own[j]),
                _ => None,
            })
        };
        let shown = self.display(part);
        let mut generics = Generics::default();
        for i in 0..params.len() {
            generics.push(&format!("T{i}"));
        }
        let fields: Vec<FieldInfo> = self
            .public_fields(part)
            .into_iter()
            .map(|f| {
                let declared = renumber(self, f.ty);
                let ty = self.read_ty(&ShapeField {
                    ty: declared,
                    ..f.clone()
                });
                FieldInfo {
                    name: f.name,
                    ty,
                    declared,
                    span: Span::DUMMY,
                    readonly: f.readonly,
                    optional: f.optional,
                    has_default: false,
                    default: None,
                    default_throws: vec![],
                    private_to: None,
                    weak: false,
                    declared_only: false,
                }
            })
            .collect();
        let module = match self.ty.kind(part) {
            TyKind::Adt(d, _) => self.adt(*d).map_or(0, |a| a.module),
            _ => 0,
        };
        let iface = self.alloc_def(
            Span::DUMMY,
            DefInfo::Iface(Box::new(IfaceInfo {
                name: shown.clone(),
                qual_name: shown,
                module,
                span: Span::DUMMY,
                generics,
                fields,
                methods: vec![],
                parents: vec![],
                decl: Default::default(),
            })),
        );
        let generic_part = renumber(self, part);
        self.part_ifaces
            .by_part
            .insert(part, (iface, params.clone()));
        self.part_ifaces.parts.insert(iface, generic_part);
        (iface, params)
    }

    /// The impl of part interface `iface` (made of `part`, over the interface's parameters)
    /// for object type `r`'s definition, over that definition's own parameters, when `r`
    /// has the part's fields: one getter per field and the setters of the writable ones.
    pub(crate) fn link_part_iface(&mut self, iface: DefId, r: TyId) {
        let Some(&part) = self.part_ifaces.parts.get(&iface) else {
            return;
        };
        crate::check_work::add_part_impl_steps(1);
        if self.link_class_part_iface(iface, part, r) {
            return;
        }
        let TyKind::Adt(d, _) = self.ty.kind(r).clone() else {
            return;
        };
        let Some(a) = self.adt(d) else {
            return;
        };
        let m = a.generics.len() as u32;
        if !self.is_object_type(r) || self.part_ifaces.linked.contains(&(iface, d)) {
            return;
        }
        let own: Vec<TyId> = (0..m).map(|i| self.ty.param(i)).collect();
        let self_ty = self.ty.intern(TyKind::Adt(d, own));
        let have = self.public_fields(self_ty);
        let want = self.public_fields(part);
        let n = self.iface(iface).map_or(0, |i| i.generics.len());
        let mut slots: Vec<Option<TyId>> = vec![None; n];
        let mut found = vec![];
        for f in &want {
            let Some(k) = have.iter().position(|g| g.name == f.name) else {
                return;
            };
            let ty = self.read_ty(&have[k]);
            let part = self.read_ty(f);
            if !self.match_ty(part, ty, &mut slots) {
                return;
            }
            found.push((k, ty));
        }
        let Some(args) = slots.into_iter().collect::<Option<Vec<TyId>>>() else {
            return;
        };
        for (f, &(_, ty)) in want.iter().zip(&found) {
            let part = self.read_ty(f);
            if self.subst(part, &args) != ty {
                return;
            }
        }
        self.part_ifaces.linked.insert((iface, d));
        let methods = found
            .iter()
            .map(|&(k, ty)| crate::collect::getters::field_getter(self, d, self_ty, k, ty))
            .collect();
        let setters = self
            .setter_fields(iface)
            .iter()
            .map(|&j| SetterSrc::Field {
                d,
                self_ty,
                index: found[j].0,
                ty: found[j].1,
            })
            .collect();
        self.impls.push(ImplDef {
            ty: self_ty,
            generics: m,
            iface,
            iface_args: args,
            methods,
        });
        let index = (self.impls.len() - 1) as u32;
        self.note_setters(index, setters);
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    PartIfaces {
        by_part, parts, linked, linked_brands, unwritable, impls, through_values,
    }
}
