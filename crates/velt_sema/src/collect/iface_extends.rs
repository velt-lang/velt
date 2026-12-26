//! Phase 3b: interface inheritance (`interface B extends A<X>`), flattened so that no later stage
//! needs to know about it:
//! - `B`'s fields and method slots are its own followed by every inherited one (substituted with
//!   the `extends` args; an interface reached twice, diamond-style, contributes once). A method
//!   `B` redeclares keeps `B`'s slot and must have the inherited signature.
//! - An inherited default method becomes a synthesized default of `B` ([`forwarder`]) calling
//!   `A`'s default, so each interface's defaults are generic over its own params plus `Self`.
//! - `IfaceInfo::parents` lists every ancestor (transitively), and a class implementing `B`
//!   also implements each ancestor (own `ImplDef`s): `T extends B` satisfies `A` bounds, and a
//!   `B` implementor converts to an `A` value.

use velt_common::{Diagnostic, Span};

use super::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::defs::{Bound, FieldInfo, IfaceMethod};
use crate::hir::{DefId, TyId};

pub(super) fn flatten_from(cx: &mut Ctx, from: u32) {
    let ifaces: Vec<DefId> = (from..cx.info.len() as u32)
        .map(DefId)
        .filter(|d| cx.iface(*d).is_some_and(|i| i.decl.is_some()))
        .collect();
    // An interface collected before `from` was flattened then (by its own unit's collection, or
    // before added std modules came): a parent there is read, never flattened again.
    let mut done: Vec<bool> = (0..cx.info.len()).map(|i| (i as u32) < from).collect();
    for &d in &ifaces {
        flatten(cx, d, &mut done, &mut vec![]);
    }
    inherit_implements(cx, from);
}

/// Flatten `d` after its parents (depth-first; `stack` detects cycles).
fn flatten(cx: &mut Ctx, d: DefId, done: &mut Vec<bool>, stack: &mut Vec<DefId>) {
    if done[d.0 as usize] {
        return;
    }
    let parents = cx.iface(d).expect("ICE: iface").parents.clone();
    stack.push(d);
    let mut ok_parents = vec![];
    for p in parents {
        if stack.contains(&p.iface) {
            let span = cx.iface(d).map_or(Span::DUMMY, |i| i.span);
            cx.err("interface inheritance cycle", span);
            continue;
        }
        let span = cx.iface(d).map_or(Span::DUMMY, |i| i.span);
        if cx.refuse_known_iface(p.iface, span) {
            continue;
        }
        flatten(cx, p.iface, done, stack);
        ok_parents.push(p);
    }
    stack.pop();
    let mut ancestors: Vec<Bound> = vec![];
    for p in &ok_parents {
        inherit_from(cx, d, p, &|_| true);
        let grand = cx.iface(p.iface).expect("ICE: iface").parents.clone();
        let substituted = grand.into_iter().map(|g| subst_bound(cx, &g, &p.args));
        for a in std::iter::once(p.clone()).chain(substituted) {
            if !ancestors.contains(&a) {
                ancestors.push(a);
            }
        }
    }
    iface_mut(cx, d).parents = ancestors;
    done[d.0 as usize] = true;
}

fn iface_mut<'a, 'm>(cx: &'a mut Ctx<'m>, d: DefId) -> &'a mut crate::defs::IfaceInfo<'m> {
    match &mut cx.info[d.0 as usize] {
        crate::defs::DefInfo::Iface(i) => i,
        _ => panic!("ICE: def {d:?} is not an interface"),
    }
}

fn subst_bound(cx: &mut Ctx, b: &Bound, args: &[TyId]) -> Bound {
    Bound {
        iface: b.iface,
        args: b.args.iter().map(|t| cx.subst(*t, args)).collect(),
    }
}

/// Append parent `p`'s (already flattened) fields and methods to `d`: those whose names `keep`
/// accepts (a synthesized `Pick` keeps some, `crate::synth_ifaces`).
pub(crate) fn inherit_from(cx: &mut Ctx, d: DefId, p: &Bound, keep: &dyn Fn(&str) -> bool) {
    let parent = cx.iface(p.iface).expect("ICE: iface");
    let (pfields, pmethods, pname) = (
        parent.fields.clone(),
        parent.methods.clone(),
        parent.name.clone(),
    );
    for mut f in pfields.into_iter().filter(|f| keep(&f.name)) {
        f.ty = cx.subst(f.ty, &p.args);
        f.declared = cx.subst(f.declared, &p.args);
        inherit_field(cx, d, f, &pname);
    }
    let n = cx.iface(d).expect("ICE: iface").generics.len() as u32;
    // Parent methods are in terms of the parent's params plus its `Self` (= `d`'s `Self`).
    let mut args = p.args.clone();
    args.push(cx.ty.param(n));
    let numbered = pmethods.into_iter().enumerate();
    for (slot, mut m) in numbered.filter(|(_, m)| keep(&m.name)) {
        // A check by units: a std parent's slot as declared while the app is collected
        // (`units::modes`).
        if let Some((mut_this, ps)) = cx.declared_slot(p.iface, slot as u32) {
            m.mut_this = mut_this;
            for (q, &mode) in m.params.iter_mut().zip(ps) {
                q.mode = mode;
            }
        }
        // A generic method's own params follow `Self`: renumber them after `d`'s `Self`.
        let mut margs = args.clone();
        margs.extend((0..m.generics.len() as u32).map(|k| cx.ty.param(n + 1 + k)));
        for bs in &mut m.generics.bounds {
            for b in bs.iter_mut() {
                *b = subst_bound(cx, b, &margs);
            }
        }
        let own = &mut m.generics;
        for t in own.constraints.iter_mut().chain(&mut own.defaults) {
            *t = t.map(|t| cx.subst(t, &margs));
        }
        inherit_method(cx, d, m, &margs, &pname);
    }
}

fn inherit_field(cx: &mut Ctx, d: DefId, f: FieldInfo, pname: &str) {
    let i = cx.iface(d).expect("ICE: iface");
    let synthesized = i.decl.get().is_none();
    let own = i.decl.get().map_or(0, |decl| decl.fields.len());
    let at = i.fields.iter().position(|g| g.name == f.name);
    let found = at.map(|k| (k < own, i.fields[k].ty, i.fields[k].span));
    match found {
        Some((_, ty, _)) if ty == f.ty => {}
        // An intersection's field (`crate::synth_ifaces`) is the meet of its parts' types,
        // checked where the intersection was made.
        Some(_) if synthesized => {}
        // A field of its own may narrow the inherited one, as in TypeScript: the interface keeps
        // its own type, checked by `check_narrowed`. Two bases that disagree are still an error
        // (TS2320).
        Some((true, ty, span)) => cx.narrowed_fields.push(NarrowedField {
            name: f.name,
            own: ty,
            inherited: f.ty,
            span,
            parent: pname.to_string(),
        }),
        Some((_, _, span)) => {
            cx.err(
                format!(
                    "field `{}` conflicts with the field inherited from `{pname}`",
                    f.name
                ),
                span,
            );
        }
        None => iface_mut(cx, d).fields.push(f),
    }
}

/// A field an interface declares over an inherited one of another type.
#[derive(Clone)]
pub(crate) struct NarrowedField {
    name: String,
    own: TyId,
    inherited: TyId,
    span: Span,
    parent: String,
}

/// A method an interface declares over an inherited one whose types differ: the parameters and the
/// result of each, and the error if they differ in more than read-only arrays.
#[derive(Clone)]
pub(crate) struct NarrowedMethod {
    own: (Vec<TyId>, TyId),
    inherited: (Vec<TyId>, TyId),
    err: Diagnostic,
}

/// TS2430 for a field that isn't assignable to the one it replaces. Object types are compared by
/// their fields, so this waits until `field_only::fill` has given them theirs.
pub(super) fn check_narrowed(cx: &mut Ctx) {
    for f in std::mem::take(&mut cx.narrowed_fields) {
        if !cx.form_assignable(f.own, f.inherited) {
            let message = format!(
                "field `{}` conflicts with the field inherited from `{}`",
                f.name, f.parent
            );
            cx.err(message, f.span);
        }
    }
    for m in std::mem::take(&mut cx.narrowed_methods) {
        let ((ps, ret), (want_ps, want_ret)) = (m.own, m.inherited);
        if !cx.same_params(&ps, &want_ps) || !cx.same_result(ret, want_ret) {
            let note = cx.mutable_param_note(&ps, &want_ps);
            cx.error(match note {
                Some(note) => m.err.with_note(note),
                None => m.err,
            });
        }
    }
}

fn inherit_method(cx: &mut Ctx, d: DefId, m: IfaceMethod, args: &[TyId], pname: &str) {
    let params: Vec<_> = m
        .params
        .iter()
        .map(|q| {
            let mut q = q.clone();
            q.ty = cx.subst(q.ty, args);
            q
        })
        .collect();
    let ret = cx.subst(m.ret, args);
    let existing = cx
        .iface(d)
        .expect("ICE: iface")
        .methods
        .iter()
        .find(|x| x.name == m.name)
        .cloned();
    if let Some(own) = existing {
        let tys = |ps: &[crate::defs::ParamSig]| ps.iter().map(|q| q.ty).collect::<Vec<_>>();
        let (own_ps, ps) = (tys(&own.params), tys(&params));
        if own.ret == ret && own.is_getter == m.is_getter && own_ps == ps {
            return;
        }
        let err = Diagnostic::error(
            format!(
                "method `{}` must have the same signature as in `{pname}`",
                m.name
            ),
            own.span,
        )
        .with_label(m.span, "inherited from here");
        // A method of its own may differ from the inherited one in read-only arrays, as one of
        // a class may (`super::readonly_sigs`): checked by `check_narrowed`.
        let i = cx.iface(d).expect("ICE: iface");
        let declared =
            (i.decl.get()).is_some_and(|x| x.methods.iter().any(|x| x.sig.name.span == own.span));
        match declared && own.is_getter == m.is_getter && cx.ty.has_readonly_arrays() {
            true => cx.narrowed_methods.push(NarrowedMethod {
                own: (own_ps, own.ret),
                inherited: (ps, ret),
                err,
            }),
            false => cx.error(err),
        }
        return;
    }
    let default = m
        .default
        .map(|def| forwarder(cx, d, &m, def, args, &params, ret));
    // A `throws` clause mentioning the parent's parameters, in `d`'s terms.
    let throws = m.throws.map(|t| crate::defs::DeclaredThrows {
        ty: t.ty.map(|e| cx.subst(e, args)),
        ..t
    });
    iface_mut(cx, d).methods.push(IfaceMethod {
        params,
        ret,
        default,
        throws,
        ..m
    });
}

/// `B.m(this, ..)` calling the parent's default `def` with `Self = B`'s `Self`.
#[allow(clippy::too_many_arguments)] // the inherited method and its substituted signature
fn forwarder(
    cx: &mut Ctx,
    d: DefId,
    m: &IfaceMethod,
    def: DefId,
    args: &[TyId],
    params: &[crate::defs::ParamSig],
    ret: TyId,
) -> DefId {
    let i = cx.iface(d).expect("ICE: iface");
    let (qual, span, module) = (i.qual_name.clone(), i.span, i.module);
    let mut generics = i.generics.clone();
    let n = generics.len() as u32;
    generics.push("Self");
    let own_args = (0..n).map(|k| cx.ty.param(k)).collect();
    generics.bounds[n as usize].push(Bound {
        iface: d,
        args: own_args,
    });
    let host = Host {
        d: Some(d),
        generics,
        span,
        module,
    };
    let self_ty = cx.ty.param(n);
    let params = params
        .iter()
        .map(|q| crate::defs::ParamSig {
            default: None,
            ..q.clone()
        })
        .collect();
    let target = Target::Default(def, args.to_vec());
    let name = format!("{qual}.{}", m.name);
    let fwd = synth_method(cx, &host, self_ty, name, params, ret, m.mut_this, target);
    cx.fn_info_mut(fwd).is_getter = m.is_getter;
    fwd
}

/// A type implementing `B` implements every ancestor of `B` too.
fn inherit_implements(cx: &mut Ctx, from: u32) {
    let adts: Vec<DefId> = (from..cx.info.len() as u32)
        .map(DefId)
        .filter(|d| cx.adt(*d).is_some_and(|a| !a.implements.is_empty()))
        .collect();
    for d in adts {
        let mut all = cx.adt(d).expect("ICE: adt").implements.clone();
        let direct = all.clone();
        for b in direct {
            let ancestors = cx
                .iface(b.iface)
                .map(|i| i.parents.clone())
                .unwrap_or_default();
            for a in ancestors {
                let a = subst_bound(cx, &a, &b.args);
                if !all.contains(&a) {
                    all.push(a);
                }
            }
        }
        cx.adt_mut(d).implements = all;
    }
}
