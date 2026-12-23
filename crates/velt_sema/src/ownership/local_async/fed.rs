//! The fields a new value may get a captured value in, for [`super::reach`] (#854). A part of
//! a new value (`ctx.app` of `new Ctx(app)`) may be the captured value only when something
//! stores a value that is not new in that field: a constructor's `this.app = app`, an
//! assignment `ctx.app = …`, a literal's `{ app }`, an initializer `out = this.app.list`, or a
//! spread or conversion copying fields. A field only ever filled with new values (`out = []`,
//! `seen = new Map()`, `{ buf: [] }`) is the request's own, so a change to it changes no
//! captured value. A field is known by the type that declares it and its position, so a store
//! through a subclass counts for the base class's field.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::Memo;
use super::reach::{fresh, plain};

/// A field: the type that declares it and its index there.
pub(super) type Field = (DefId, u32);

/// The fields some code stores a value that is not new in (module docs); `None` when the
/// program stores into a field of a type not followed here (a type parameter), which may be any.
pub(super) fn fed_fields(cx: &mut Ctx, keyed: FxHashSet<Field>) -> Option<FxHashSet<Field>> {
    // Fields fed by key (`self.out = v` through an `any`, a helper's `o[k] = v`): super::keyed.
    let mut fed = keyed;
    let mut memo = Memo::default();
    // In a check by units, std's code the program has (`lazy_std::walks`), asked before a
    // definition is read (reading decodes it): the rest never runs for the program.
    crate::body::lazy_std::prepare_walk(cx);
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        let kept = cx.kept_code(d).map(|k| k.fed.clone());
        let found = match kept {
            Some(kept) => {
                if crate::body::lazy_std::kept_check() {
                    let found = stores(cx, d, &mut memo);
                    assert_eq!(
                        format!("{kept:?}"),
                        format!("{found:?}"),
                        "ICE: the stores kept of std's definition {i}"
                    );
                }
                kept
            }
            None => stores(cx, d, &mut memo),
        };
        let Some(found) = found else {
            continue;
        };
        if found.any {
            return None;
        }
        for (field, value) in found.stores {
            let ours = |v: &Expr| own(cx, v, &mut memo);
            if !fed.contains(&field) && !value.as_ref().is_some_and(ours) {
                fed.insert(field);
            }
        }
    }
    Some(fed)
}

/// What the code of one definition stores in fields.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fed {
    /// It stores into a field of a type not followed here: any field may be fed.
    any: bool,
    /// The fields it stores a value in that is not new, or (`Some`) a value of a call that a
    /// program may add methods to: whether that is a new one is the program's.
    stores: Vec<(Field, Option<Expr>)>,
}

/// [`stores`] of every definition.
pub(crate) fn all_stores(cx: &mut Ctx) -> Vec<Option<Fed>> {
    let mut memo = Memo::default();
    (0..cx.info.len() as u32)
        .map(|i| stores(cx, DefId(i), &mut memo))
        .collect()
}

/// What definition `d` stores in fields; `None`: nothing but new values.
fn stores(cx: &mut Ctx, d: DefId, memo: &mut Memo) -> Option<Fed> {
    let library = super::changes::in_library(cx, d);
    let mut stores = vec![];
    match cx.defs.get(d.0 as usize)?.as_ref()? {
        Def::Fn(f) => walk::block(&f.body.block, &mut Stores(&mut stores)),
        Def::Global(g) => walk::expr(&g.init, &mut Stores(&mut stores)),
        Def::Adt(a) => {
            for (k, f) in a.fields.iter().enumerate() {
                if let Some(v) = &f.default {
                    stores.push(Store::Field((d, k as u32), v.clone()));
                    walk::expr(v, &mut Stores(&mut stores));
                }
            }
            for init in &a.inherited_inits {
                stores.push(Store::Field((d, init.field), init.init.clone()));
                walk::expr(&init.init, &mut Stores(&mut stores));
            }
        }
        _ => {}
    }
    let mut out = Fed::default();
    for s in stores {
        let (field, value) = match s {
            Store::Field((d, k), value) => match declaring(cx, d, k) {
                Some(f) => (f, value),
                None => continue,
            },
            Store::Named(ty, k, value) => match field_of(cx, ty, k) {
                Some(f) => (f, value),
                // A store into a field of a type parameter: any field may be fed. Library
                // code is left out, as it stores into the program's types only through
                // values it was given.
                None => {
                    out.any |= !library;
                    continue;
                }
            },
            Store::Every(ty) => {
                let n = field_count(cx, ty);
                let fields = (0..n).filter_map(|k| field_of(cx, ty, k));
                out.stores.extend(fields.map(|f| (f, None)));
                continue;
            }
        };
        let dispatched = matches!(
            value.kind,
            E::Call {
                callee: Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. },
                ..
            }
        );
        if dispatched && !plain(cx, value.ty) {
            out.stores.push((field, Some(value)));
        } else if !own(cx, &value, memo) {
            out.stores.push((field, None));
        }
    }
    (out.any || !out.stores.is_empty()).then_some(out)
}

/// Is a value stored by `value` the request's own: one that holds no reference, or a new one?
pub(super) fn own(cx: &mut Ctx, value: &Expr, memo: &mut Memo) -> bool {
    plain(cx, value.ty) || matches!(value.kind, E::Lit(_) | E::Closure(_)) || fresh(cx, value, memo)
}

/// The ADT a value of `t` is (seen through an option).
pub(super) fn adt_of(cx: &Ctx, t: TyId) -> Option<DefId> {
    let t = match cx.ty.kind(t) {
        TyKind::Option(inner, _) => *inner,
        _ => t,
    };
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => Some(*d),
        _ => None,
    }
}

fn field_count(cx: &Ctx, t: TyId) -> u32 {
    adt_of(cx, t)
        .and_then(|d| cx.adt(d))
        .map_or(0, |a| a.fields.len() as u32)
}

/// Field `k` of a value of type `t`, as the type declaring it knows it.
pub(super) fn field_of(cx: &Ctx, t: TyId, k: u32) -> Option<Field> {
    declaring(cx, adt_of(cx, t)?, k)
}

/// Field `k` of ADT `d`, as the class declaring it knows it: a base class's fields are a
/// prefix of its subclasses'.
pub(super) fn declaring(cx: &Ctx, d: DefId, k: u32) -> Option<Field> {
    let mut d = d;
    if k as usize >= cx.adt(d)?.fields.len() {
        return None;
    }
    for _ in 0..64 {
        let Some(TyKind::Adt(b, _)) = cx.adt(d)?.base.map(|b| cx.ty.kind(b).clone()) else {
            break;
        };
        if (k as usize) < cx.adt(b)?.fields.len() {
            d = b;
        } else {
            break;
        }
    }
    Some((d, k))
}

/// What a body stores in fields: a value in a field of an ADT, or in field `index` of a value
/// of a type, or every field of a type (a spread copies them all).
enum Store {
    Field(Field, Expr),
    Named(TyId, u32, Expr),
    Every(TyId),
}

struct Stores<'a>(&'a mut Vec<Store>);

impl Visit for Stores<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                if let E::Field { base, index, .. } = &place.kind {
                    self.0
                        .push(Store::Named(base.ty, *index, (**value).clone()));
                }
            }
            E::AdtLit { fields, .. } => {
                for (i, v) in fields.iter().enumerate() {
                    self.0.push(Store::Named(e.ty, i as u32, v.clone()));
                }
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SpreadObject),
                ..
            } => self.0.push(Store::Every(e.ty)),
            _ => {}
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::sparse::sparse! {
    Fed { any, stores, }
}
