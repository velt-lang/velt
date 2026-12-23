//! Instances of generic code at tuples with an array rest. `readonly [string, ...number[]]` and
//! `readonly [number, ...string[]]` are both `(string | number)[]` for lowering, so generic code
//! has one instance for both. A type in it that depends on the types by position (`R[0]`, a
//! conditional type over `R`) has one entry there too (`hir::Program::type_ops`): where the two
//! need different ones, the values of one would be read as the other's. That is refused.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{AdtKind, TyId, TyKind};
use crate::types::{children, Types};

/// Reports each deferred type reduced to two types at type arguments that `erase` makes one,
/// when one of them holds a tuple with an array rest. `erase`: the type lowering sees.
pub(crate) fn check_one_entry(cx: &mut Ctx, erase: &mut dyn FnMut(&mut Types, TyId) -> TyId) {
    if cx.ty.array_rests.is_empty() {
        return;
    }
    let mut reduced: Vec<(TyId, TyId)> = cx.type_level.reduced.clone().into_iter().collect();
    reduced.sort_unstable();
    // By the erased deferred type: the first one, what it reduced to, and that erased.
    let mut seen: FxHashMap<TyId, (TyId, TyId, TyId)> = FxHashMap::default();
    for (op, to) in reduced {
        if cx.ty.has_error(to) {
            continue;
        }
        let (at, erased) = (erase(&mut cx.ty, op), erase(&mut cx.ty, to));
        let (first, first_to, first_erased) = *seen.entry(at).or_insert((op, to, erased));
        if first_erased != erased && (holds_rest(cx, first) || holds_rest(cx, op)) {
            refuse(cx, (first, first_to), (op, to));
        }
    }
}

/// Does the deferred type `op` mention a tuple with an array rest, at any depth that erasure
/// reaches: also in a function type, and in the fields of an object type?
fn holds_rest(cx: &mut Ctx, op: TyId) -> bool {
    let mut seen = FxHashSet::default();
    let mut work = vec![op];
    while let Some(t) = work.pop() {
        // (The limit ends the walk of a type that refers to itself at a growing argument, which
        // is an error already.)
        if cx.ty.array_rest_of(t).is_some() || seen.len() > 10_000 {
            return true;
        }
        if !seen.insert(t) {
            continue;
        }
        work.extend(children(cx.ty.kind(t)));
        if let Some(members) = cx.union_members(t) {
            work.extend(members);
        } else if let TyKind::Adt(d, args) = cx.ty.kind(t).clone() {
            let fields: Vec<TyId> = (cx.adt(d).into_iter())
                .filter(|a| a.kind != AdtKind::Class)
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            work.extend(fields.into_iter().map(|f| cx.subst(f, &args)));
        }
    }
    false
}

fn refuse(cx: &mut Ctx, (a, a_to): (TyId, TyId), (b, b_to): (TyId, TyId)) {
    let args = |cx: &Ctx, op: TyId| match cx.ty.kind(op) {
        TyKind::Op(_, args) => args.clone(),
        _ => vec![],
    };
    let (xs, ys) = (args(cx, a), args(cx, b));
    let differ = xs.iter().zip(&ys).find(|(x, y)| x != y);
    let (x, y) = differ.map_or((a, b), |(&x, &y)| (x, y));
    let site = |op: &TyId| cx.type_level.op_sites.get(op).copied();
    let span = [b, a].iter().find_map(site).unwrap_or(Span::DUMMY);
    let (x, y) = (cx.display(x), cx.display(y));
    let (x_to, y_to) = (cx.display(a_to), cx.display(b_to));
    cx.error(
        Diagnostic::error(
            format!("this type is `{x_to}` at `{x}` and `{y_to}` at `{y}`, which is not supported yet in one program (#4885)"),
            span,
        )
        .with_note("the tuples are arrays of the same elements when the program runs, and generic code is compiled once for them; give the element a type parameter of its own (`<X, A extends readonly unknown[]>(t: readonly [X, ...A]): X`), or use a function for each"),
    );
}
