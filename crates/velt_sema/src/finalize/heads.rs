//! The classes of std's unit a program has by their head alone: those of modules it doesn't load, which
//! its tables may name (#7066). Lowering lays out no value of one (`hir::Defs::is_head`).

use rustc_hash::FxHashSet;

use crate::body::lazy_std::Met;
use crate::ctx::Ctx;
use crate::hir::{AdtDef, AdtKind, Def, DefId, InterfaceDef, TyId, TyKind};
use crate::units::codec::AdtHead;
use crate::visit_ref;

/// The classes lowering makes values of by itself, also where the program doesn't load their module
/// (velt_vir `class_named`): built with their fields.
const MADE_BY_LOWERING: [&str; 4] = [
    velt_common::std_item!(prelude_iter, "Generator"),
    velt_common::std_item!(prelude_async_generator, "AsyncGenerator"),
    concat!(velt_common::std_module!(lang_proxy), "/array::ArrayMethod"),
    velt_common::std_hook!(array_method),
];

/// What stands for definition `i` of std's unit where that is a class of a module the program doesn't
/// load: without values (`finalize::without_values`), and without its fields, which nothing asks of a type no value has. Its
/// name, by which it is found, is all that is read of its record: the program names a few of the
/// hundreds there are, and to build each from its whole record cost more than those it has.
///
/// Not one the app's code names (`named`, of [`named`]): a value of it is laid out there.
pub(super) fn of(cx: &Ctx, i: usize, named: &FxHashSet<DefId>) -> Option<Def> {
    let (kind, _) = cx.unit_sums.places.get(i)?;
    if crate::body::lazy_std::exists(cx, DefId(i as u32)) {
        return None;
    }
    if named.contains(&DefId(i as u32)) {
        return None;
    }
    if kind == crate::units::kind::IFACE {
        let (name, generics) = cx.info.iface_head(i)?;
        return Some(Def::Interface(InterfaceDef {
            name: crate::iface_names::in_program(cx, DefId(i as u32), &name),
            generics: generics as u32,
            fields: vec![],
            methods: vec![],
            span: velt_common::Span::DUMMY,
        }));
    }
    let head = cx.info.adt_head(i)?;
    if head.kind != AdtKind::Class || MADE_BY_LOWERING.contains(&head.qual_name.as_str()) {
        return None;
    }
    Some(of_class(head))
}

/// What stands for definition `i`, which no code the program reaches has a value of ([`is_unmet`]), where
/// that code tests a value for it: the class by its head.
pub(super) fn tested(cx: &Ctx, i: usize, met: &Met) -> Option<Def> {
    let head = (met.tested.contains(&DefId(i as u32))).then(|| cx.info.adt_head(i))??;
    (head.kind == AdtKind::Class).then(|| of_class(head))
}

fn of_class(head: AdtHead) -> Def {
    Def::Adt(AdtDef {
        name: head.qual_name,
        kind: head.kind,
        generics: head.generics as u32,
        fields: vec![],
        is_copy: false,
        declared_struct: false,
        c_struct: false,
        c_type: false,
        absent: true,
        private_fields: false,
        opaque: false,
        base: None,
        inherited_inits: vec![],
        ctor: None,
        dispose: None,
        to_string: None,
        to_json: None,
        inspect: None,
        accessors: vec![],
        vtable: vec![],
        span: velt_common::Span::DUMMY,
    })
}

/// Is definition `i` of std's unit a type that no code the program reaches has met (`met`,
/// `lazy_std::types_met`), nor code of its own names (`named`)?
pub(super) fn is_unmet(cx: &Ctx, i: usize, met: Option<&Met>, named: &FxHashSet<DefId>) -> bool {
    use crate::units::kind;
    let (Some(met), Some((kind, _))) = (met, cx.unit_sums.places.get(i)) else {
        return false;
    };
    let d = DefId(i as u32);
    let made = || {
        cx.info
            .adt_head(i)
            .is_some_and(|h| MADE_BY_LOWERING.contains(&h.qual_name.as_str()))
    };
    matches!(kind, kind::ADT | kind::ENUM | kind::IFACE)
        && !met.types.contains(&d)
        && !named.contains(&d)
        && !cx.shared_shapes.contains(&d)
        && !made()
}

/// The classes of modules the program doesn't load that code of the app's own names, and what those
/// hold. A program can't import one without loading its module, but code made for it names some: what
/// is thrown may be of any class of error, and std's unit knows every one, so that the source generator
/// of `JSON.stringify` writes a function for each. Definitions from `std_defs` on are the app's.
pub(super) fn named(cx: &Ctx, std_defs: usize) -> FxHashSet<DefId> {
    let mut found = FxHashSet::default();
    if std_defs == 0 {
        return found;
    }
    let mut work: Vec<TyId> = vec![];
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let again = cx.unit_glue.iter().map(|d| d.0 as usize);
    for i in (std_defs..cx.info.len()).chain(again) {
        let mut note = |t: TyId| {
            if seen.insert(t) {
                work.push(t);
            }
        };
        if let Some(Some(Def::Fn(f))) = cx.defs.get(i) {
            note(f.ret);
            f.throws.into_iter().for_each(&mut note);
            f.body.locals.iter().for_each(|l| note(l.ty));
        }
        visit_ref::def_exprs(cx, DefId(i as u32), &mut |e| note(e.ty));
    }
    while let Some(t) = work.pop() {
        let kind = cx.ty.kind(t);
        let mut parts = crate::types::children(kind);
        if let TyKind::Adt(d, _) | TyKind::Dyn(d, _) = *kind {
            if !crate::body::lazy_std::exists(cx, d) && found.insert(d) {
                if let Some(a) = cx.adt(d) {
                    parts.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
                }
            }
        }
        work.extend(parts.into_iter().filter(|&t| seen.insert(t)));
    }
    found
}
