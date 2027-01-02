//! The code of std's JSON generators that a check can do without. What `JSON.parse<T>` and
//! `JSON.stringify<T>` do with a `T` of plain data runs no code of the program's, every such `T`
//! can be read and written, and a caller is checked against the declaration of the generated
//! function, not its body. So where the check relies on what is known of std
//! (`crate::std_known`), it neither asks the generators for that code nor checks it: in a program
//! with many types read from JSON that was a quarter of the check.
//!
//! Any other type is the generators' to say: a class, a union, a value that may be `undefined`, a
//! function, an `any` (velt/encoding/json/generate/parse_check.velt).

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{AdtInfo, FieldInfo};
use crate::hir::{AdtKind, DefId, FloatTy, Nothing, TyId, TyKind};

/// The generators whose code this is about.
const GENERATORS: [&str; 3] = [
    "velt/encoding/json/generate/read",
    // (No code at all for plain data: writing it meets no error.)
    "velt/encoding/json/generate/fault",
    "velt/encoding/json/generate/write",
];

/// Those of [`GENERATORS`] that write.
const WRITERS: [&str; 2] = [
    "velt/encoding/json/generate/fault",
    "velt/encoding/json/generate/write",
];

/// Can the check do without the code of generated function `d` for the types `targs`? `plain`:
/// types known to be plain data from earlier calls, grown by this one.
pub(super) fn does_without(
    cx: &mut Ctx,
    d: DefId,
    targs: &[TyId],
    plain: &mut FxHashSet<TyId>,
) -> bool {
    crate::std_known::in_use(cx)
        && (cx.generator_of(d)).is_some_and(|g| GENERATORS.contains(&g.spec.as_str()))
        && of_std(cx, d)
        && !targs.is_empty()
        // Object types that hold the fields of the types extending them
        // (`crate::collect::extended_layouts`): what can be read depends on how they are used.
        && cx.objects.layouts.families.is_empty()
        && is_plain(cx, targs, plain)
}

/// Is function `d` one of std's?
pub(super) fn of_std(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|f| cx.modules[f.module].is_std)
}

/// Can generated function `d` be generated for the types `targs` whatever the program does, so that
/// asking for it refuses none? One of std's, of plain data; a writer also of the program's classes and
/// of values that may be `undefined` in an object.
pub(super) fn never_fails(
    cx: &mut Ctx,
    d: DefId,
    targs: &[TyId],
    plain: &mut FxHashSet<TyId>,
) -> bool {
    if targs.is_empty() || !of_std(cx, d) || !cx.objects.layouts.families.is_empty() {
        return false;
    }
    let writes = (cx.generator_of(d)).is_some_and(|g| WRITERS.contains(&g.spec.as_str()));
    is_plain(cx, targs, plain) || (writes && is_written(cx, targs))
}

/// Are values of the types `ts` data a writer takes ([`never_fails`])?
fn is_written(cx: &mut Ctx, ts: &[TyId]) -> bool {
    let undefined =
        |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Option(_, n) if *n != Nothing::Null);
    if ts.iter().any(undefined) {
        return false;
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut stack = ts.to_vec();
    while let Some(t) = stack.pop() {
        if !seen.insert(t) || parts(cx, t, &mut stack) {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Option(e, _) => stack.push(e),
            TyKind::Adt(d, args) if !cx.declared_in_std(d) => {
                let Some(a) = cx.adt(d).filter(|a| a.kind == AdtKind::Class) else {
                    return false;
                };
                // A `toJSON` may give what has no JSON form, one of a subclass too.
                let gives = a.methods.contains_key(crate::hooks::TO_JSON);
                if a.base.is_some() || a.c_type || gives || cx.has_subclass(d) {
                    return false;
                }
                let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
                stack.extend(fields.into_iter().map(|f| cx.subst(f, &args)));
            }
            _ => return false,
        }
    }
    true
}

/// Are the types `ts` plain data: numbers, booleans, strings, enums, `null`, and arrays, tuples,
/// records and object types of those?
fn is_plain(cx: &mut Ctx, ts: &[TyId], plain: &mut FxHashSet<TyId>) -> bool {
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut stack = ts.to_vec();
    while let Some(t) = stack.pop() {
        if plain.contains(&t) || !seen.insert(t) {
            continue;
        }
        if !parts(cx, t, &mut stack) {
            return false;
        }
    }
    // Each was walked to its end.
    plain.extend(seen);
    true
}

/// Adds the types that `t` is made of to `out`; false when `t` is no plain data itself.
fn parts(cx: &mut Ctx, t: TyId, out: &mut Vec<TyId>) -> bool {
    match cx.ty.kind(t).clone() {
        // An `f16` can be written, not read.
        TyKind::Int(_) | TyKind::Float(FloatTy::F32 | FloatTy::F64) => {}
        TyKind::Bool | TyKind::Str => {}
        TyKind::Array(e) if cx.ty.array_rest_of(t).is_none() => out.push(e),
        TyKind::Tuple(es) => out.extend(es),
        TyKind::Option(e, Nothing::Null) => out.push(e),
        TyKind::Adt(d, args) => {
            if let Some((key, value)) = cx.record_type_args(t) {
                out.push(value);
                return key == cx.ty.str_;
            }
            if let Some(e) = cx.enum_info(d) {
                // The generated code of an enum without members doesn't parse.
                return !e.is_union
                    && !e.variants.is_empty()
                    && e.variants.iter().all(|v| v.payload.is_empty());
            }
            // An interface with only fields is an object type too (`crate::collect::field_only`).
            let object =
                |a: &&AdtInfo<'_>| a.kind == AdtKind::Anon || cx.field_only_of.contains_key(&d);
            let Some(a) = cx.adt(d).filter(object).filter(|a| is_data(a)) else {
                return false;
            };
            let fields: Vec<TyId> = (a.fields.iter()).map(|f| f.declared).collect();
            for f in fields {
                let f = cx.subst(f, &args);
                out.push(f);
            }
            return cx.brand_base(t).is_none();
        }
        _ => return false,
    }
    true
}

/// Has object type `a` fields of its own names and nothing else?
fn is_data(a: &AdtInfo<'_>) -> bool {
    // `#…`, `[…]`, `<…>`: a name the compiler made, or a symbol.
    let own =
        |f: &FieldInfo| !f.name.starts_with(['#', '[', '<']) && f.private_to.is_none() && !f.weak;
    a.base.is_none()
        && a.methods.is_empty()
        && a.ctor.is_none()
        && !(a.c_struct || a.c_type || a.has_dispose)
        && a.fields.iter().all(own)
}
