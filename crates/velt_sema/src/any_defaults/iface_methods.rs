//! The default methods of interfaces called through `any`. A class that implements an interface of
//! the program takes over the default methods it doesn't have itself, and Node's objects have them
//! as any other method. The `any` table names methods of the class, so such a method gets an entry
//! there: a method of the class that calls the default with the interface's type arguments and the
//! class, and fills in the defaults of its parameters as [`super::default_entry`] does.

use super::{entry_params, fill_defaults, filled_params};
use crate::collect::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, PassMode, TyId, TyKind};

/// A default method a class takes over from an interface it implements.
pub(crate) struct Inherited {
    pub name: String,
    /// The default body.
    pub def: DefId,
    /// The interface's type arguments, in terms of the class's type parameters.
    pub args: Vec<TyId>,
}

/// The default methods of the program's interfaces that class `d` says it implements, whether or
/// not it has methods of these names itself.
pub(crate) fn inherited(cx: &Ctx, d: DefId) -> Vec<Inherited> {
    let mut out = vec![];
    for b in cx.adt(d).map_or(&[][..], |a| &a.implements) {
        let Some(i) = (cx.iface(b.iface)).filter(|i| !cx.scopes[i.module].is_std) else {
            continue;
        };
        out.extend(i.methods.iter().filter_map(|m| {
            Some(Inherited {
                name: m.name.clone(),
                def: m.default?,
                args: b.args.clone(),
            })
        }));
    }
    out
}

/// The entry of default method `m` in the `any` table of class `d`. `None` for one with type
/// parameters of its own and for a generator.
pub(crate) fn entry(cx: &mut Ctx, d: DefId, m: &Inherited) -> Option<DefId> {
    let f = cx.fn_info(m.def);
    if f.generics.len() != m.args.len() + 1 || f.is_generator {
        return None;
    }
    let mut_this = f.this.as_ref()?.mode == PassMode::BorrowMut;
    let (mut params, mut ret, is_async) = (f.params.clone(), f.ret, f.is_async);
    let host = Host::adt(cx, d);
    let own: Vec<TyId> = (0..host.generics.len() as u32)
        .map(|i| cx.ty.param(i))
        .collect();
    let self_ty = cx.ty.intern(TyKind::Adt(d, own));
    let mut targs = m.args.clone();
    targs.push(self_ty);
    if is_async {
        if let (Some(v), Some(e)) = (cx.ty.promise_payload(ret), cx.fn_throws(m.def)) {
            ret = cx.ty.promise_rejecting(v, e);
        }
    }
    // The table is made after `readonly::erase` (`default_entry`): the definition has the final
    // types.
    if let Some(Def::Fn(fd)) = &cx.defs[m.def.0 as usize] {
        for (p, hp) in params.iter_mut().zip(fd.params.iter().skip(1)) {
            p.ty = hp.ty;
        }
    }
    // (A default of a type parameter's type stays the caller's to give.)
    let mut filled = filled_params(cx, m.def);
    filled.retain(|&i| !cx.ty.mentions_param(params[i].ty));
    for p in &mut params {
        if let Some(d) = p.default.as_mut() {
            cx.erase_expr(d);
        }
        p.ty = cx.subst(p.ty, &targs);
    }
    let ret = cx.erase_type(ret);
    let ret = cx.subst(ret, &targs);
    let (params, defaults) = entry_params(cx, params, &filled);
    let qual = cx.adt(d)?.qual_name.clone();
    let name = format!("{qual}.<any {}>", m.name);
    let target = Target::Default(m.def, targs);
    let entry = synth_method(cx, &host, self_ty, name, params, ret, mut_this, target);
    fill_defaults(cx, entry, 1, &filled, defaults);
    Some(entry)
}
