//! Phase 2: the shape of every type definition — generic bounds, fields (class fields laid out
//! base-first), base classes, `implements` lists, enum variants, interface fields.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::ItemDefs;
use crate::ctx::Ctx;
use crate::defs::{Bound, DefInfo, FieldInfo, VariantInfo};
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::resolve::TyEnv;
use crate::weak_types::WeakPlace;

pub(super) fn resolve_shapes(cx: &mut Ctx, items: &ItemDefs) {
    let mut defs: Vec<DefId> = items.clone();
    defs.sort();
    for &d in &defs {
        shape(cx, d);
    }
    let classes: Vec<DefId> = defs
        .iter()
        .copied()
        .filter(|d| cx.adt(*d).is_some())
        .collect();
    for d in classes {
        layout_fields(cx, d, &mut vec![]);
    }
    for d in defs {
        check_finite(cx, d);
    }
}

/// Resolve `d`'s shape, unless it already is (or is being resolved).
fn shape(cx: &mut Ctx, d: DefId) {
    if cx.shaped.contains(&d) || cx.shaping.contains(&d) {
        return;
    }
    let declared = match &cx.info[d.0 as usize] {
        DefInfo::Iface(i) => i.decl.is_some(),
        DefInfo::Adt(a) => a.decl.is_some(),
        DefInfo::Enum(e) => e.decl.is_some(),
        _ => false,
    };
    if !declared {
        return;
    }
    cx.shaping.push(d);
    match &cx.info[d.0 as usize] {
        DefInfo::Iface(_) => iface_shape(cx, d),
        DefInfo::Adt(_) => adt_shape(cx, d),
        DefInfo::Enum(_) => enum_shape(cx, d),
        _ => {}
    }
    cx.shaping.pop();
    cx.shaped.insert(d);
}

/// While shapes are resolved: make object type `d`'s fields known now (for a utility type in a
/// field type), shaping it, the interfaces it extends and its base classes first. `Err` names
/// a type whose fields are needed while they are being resolved (a cycle through utility
/// types).
pub(crate) fn ensure_fields(cx: &mut Ctx, d: DefId) -> Result<(), DefId> {
    if cx.shapes_done || cx.shaped.contains(&d) && cx.laid_out.contains(&d) {
        return Ok(());
    }
    if cx.shaping.contains(&d) {
        return Err(d);
    }
    if let Some(&iface) = cx.field_only_of.get(&d) {
        return ensure_fields(cx, iface);
    }
    shape(cx, d);
    if let Some(i) = cx.iface(d) {
        let parents: Vec<DefId> = i.parents.iter().map(|p| p.iface).collect();
        for p in parents {
            ensure_fields(cx, p)?;
        }
        return Ok(());
    }
    if let Some(base) = cx.adt(d).and_then(|a| a.base) {
        if let Some((bd, _)) = cx.class_of(base) {
            ensure_fields(cx, bd)?;
        }
    }
    if cx.adt(d).is_some() {
        layout_fields(cx, d, &mut vec![]);
    }
    Ok(())
}

/// Structs and enums are stored inline, so one cannot contain itself by value. A field-only
/// interface's object type is the exception: lowering boxes one that contains itself (#376),
/// so the search stops there.
pub(super) fn check_finite(cx: &mut Ctx, d: DefId) {
    let (name, span, n) = match &cx.info[d.0 as usize] {
        DefInfo::Adt(a) if a.kind != AdtKind::Class => (a.name.clone(), a.span, a.generics.len()),
        DefInfo::Enum(e) => (e.name.clone(), e.span, e.generics.len()),
        _ => return,
    };
    let start = self_type(cx, d, n);
    if contains_by_value(cx, start, d, &mut vec![], 0) {
        let note: String = match cx.is_c_struct(d) {
            true => "a C struct can't hold itself: C holds fields by value; point at it with a `Ptr<T> | null` field".into(),
            false => "recursive data needs indirection: make it a `class` (heap-allocated) or use an array".into(),
        };
        cx.error(
            velt_common::Diagnostic::error(
                format!("recursive type `{name}` has infinite size"),
                span,
            )
            .with_note(note),
        );
    }
}

/// Does a value of type `t` (transitively, by value) contain a value of def `target`?
fn contains_by_value(
    cx: &mut Ctx,
    t: TyId,
    target: DefId,
    seen: &mut Vec<TyId>,
    depth: u32,
) -> bool {
    if depth > 32 || seen.contains(&t) {
        return false;
    }
    seen.push(t);
    let parts: Vec<TyId> = match cx.ty.kind(t).clone() {
        TyKind::Adt(d, args) => {
            let tys: Vec<TyId> = match &cx.info[d.0 as usize] {
                DefInfo::Adt(a)
                    if a.kind != AdtKind::Class && !cx.field_only_of.contains_key(&d) =>
                {
                    a.fields.iter().map(|f| f.ty).collect()
                }
                DefInfo::Enum(e) => e.variants.iter().flat_map(|v| v.payload.clone()).collect(),
                _ => vec![],
            };
            tys.into_iter().map(|f| cx.subst(f, &args)).collect()
        }
        TyKind::Tuple(ts) => ts,
        TyKind::Option(x, _) => vec![x],
        TyKind::Result(a, b) => vec![a, b],
        _ => vec![],
    };
    parts.into_iter().any(|p| {
        matches!(cx.ty.kind(p), TyKind::Adt(d, _) if *d == target)
            || contains_by_value(cx, p, target, seen, depth + 1)
    })
}

/// Bounds of generic params `gs` (resolved in `env`, which already names them).
pub(crate) struct ParamBounds {
    /// Interface bounds per parameter (`T extends A & B`).
    pub bounds: Vec<Vec<Bound>>,
    /// Per parameter, a bound that is a type (`T extends Record<string, V>`); empty when no
    /// parameter has one. See `Generics::constraints`.
    pub constraints: Vec<Option<TyId>>,
}

pub(crate) fn resolve_bounds(cx: &mut Ctx, gs: &[ast::GenericParam], env: &TyEnv) -> ParamBounds {
    let mut out = ParamBounds {
        bounds: vec![],
        constraints: vec![],
    };
    for (i, g) in gs.iter().enumerate() {
        let mut bounds = vec![];
        for b in &g.bounds {
            let ty = cx.resolve_type(b, env);
            let ty = cx.with_enum_members(ty, b, env);
            match as_bound(cx, ty) {
                Some(Ok(bound)) => bounds.push(bound),
                Some(Err(ty)) => {
                    // An object type bound (`T extends { name: string }`) also reads and writes
                    // its fields in the body, through an interface of them that each type
                    // argument implements with its own fields (deferred-types.md "Structural
                    // bounds").
                    if let Some(b) = cx.object_bound(ty, env, b.span) {
                        bounds.push(b);
                    }
                    out.constraints.resize(i + 1, None);
                    match out.constraints[i] {
                        None => out.constraints[i] = Some(ty),
                        Some(_) => cx.err(
                            "a type parameter with more than one bound that is not an interface is not supported yet (#350)",
                            b.span,
                        ),
                    }
                }
                None => {}
            }
        }
        out.bounds.push(bounds);
    }
    if !out.constraints.is_empty() {
        out.constraints.resize(gs.len(), None);
        let first = gs
            .first()
            .and_then(|g| env.params.iter().rposition(|p| *p == g.name.name));
        inherit_bounds(cx, &mut out, first.unwrap_or(usize::MAX));
    }
    out
}

/// `B extends A`, `A extends { v: number }`: `B` has the bounds of `A` too, wherever `A` is among
/// the parameters, the first of which is number `first`.
fn inherit_bounds(cx: &Ctx, out: &mut ParamBounds, first: usize) {
    let parent = |i: usize| match cx.ty.kind(out.constraints[i]?) {
        TyKind::Param(p) => (*p as usize).checked_sub(first),
        _ => None,
    };
    let parents: Vec<Option<usize>> = (0..out.bounds.len()).map(parent).collect();
    for i in 0..parents.len() {
        let (mut at, mut more) = (parents[i], vec![]);
        // (A chain that comes back to itself is reported elsewhere.)
        for _ in 0..parents.len() {
            let Some(p) = at.filter(|&p| p != i && p < parents.len()) else {
                break;
            };
            more.extend(out.bounds[p].iter().cloned());
            at = parents[p];
        }
        for b in more {
            if !out.bounds[i].contains(&b) {
                out.bounds[i].push(b);
            }
        }
    }
}

/// `ty` written as a bound: `Ok` with an interface bound, `Err` with a type that is no
/// interface, `None` for an error type (reported).
fn as_bound(cx: &Ctx, ty: TyId) -> Option<Result<Bound, TyId>> {
    match cx.ty.kind(ty) {
        TyKind::Dyn(iface, args) => Some(Ok(Bound {
            iface: *iface,
            args: args.clone(),
        })),
        // A field-only interface written as a type is its object type; here it is the bound.
        TyKind::Adt(d, args) if cx.field_only_of.contains_key(d) => Some(Ok(Bound {
            iface: cx.field_only_of[d],
            args: args.clone(),
        })),
        TyKind::Error => None,
        _ => Some(Err(ty)),
    }
}

/// A type expression that must name an interface (`extends` bound / `implements` entry).
pub(crate) fn iface_bound(cx: &mut Ctx, t: &ast::TypeExpr, env: &TyEnv) -> Option<Bound> {
    let ty = cx.resolve_type(t, env);
    match as_bound(cx, ty)? {
        Ok(b) => Some(b),
        // TypeScript takes a class as the interface of its instances (`interface S extends
        // Error`, `implements A`); Velt doesn't yet (#6342).
        Err(ty) if cx.class_of(ty).is_some() => {
            let tn = cx.display(ty);
            let d = Diagnostic::error(
                format!("`{tn}` is not an interface but a class: a class used as an interface is not supported yet (#6342)"),
                t.span,
            )
            .with_note(format!(
                "write the members you need out in an interface without `{tn}`, with a method, which the classes then `implements` (an interface of fields only is a data type, and no class instance is one)"
            ));
            cx.error(d);
            None
        }
        Err(ty) => {
            let tn = cx.display(ty);
            cx.err(format!("`{tn}` is not an interface"), t.span);
            None
        }
    }
}

fn field_info<'m>(
    cx: &mut Ctx<'m>,
    owner: DefId,
    f: &'m ast::Field,
    env: &TyEnv,
    place: WeakPlace,
) -> FieldInfo {
    cx.decl_spelling += 1;
    if f.is_protected {
        let key = cx.member_key(env.module, &f.name);
        cx.protected_names.insert(key);
    }
    let untyped = crate::field_inference::unstated(f)
        || (f.default.as_ref())
            .is_some_and(|e| crate::field_inference::lacks_args(cx, env.module, &f.ty, e));
    let (mut ty, mut weak) = match untyped {
        true => {
            let ty = crate::field_inference::field_type(cx, owner, env.module, f);
            (ty, false)
        }
        false => cx.resolve_weak_annotation(&f.ty, env, place, &mut |cx, t, env| {
            cx.resolve_field_type(t, env)
        }),
    };
    cx.decl_spelling -= 1;
    if weak && f.optional {
        cx.err("`weak` with `?` is not implemented yet (#3119)", f.ty.span);
        weak = false;
    }
    cx.note_written_type(f.name.span, f.ty.span);
    let declared = ty;
    // `a?: T` is `T | undefined` (`a?: T | null` is `T | null | undefined`); `q?: any`: an
    // `any` holds the `undefined` of a left-out field itself.
    if f.optional
        && !cx.ty.nothing_of(ty).is_some_and(|n| n.has_undefined())
        && ty != cx.ty.error
        && cx.dynamic(ty).is_none()
    {
        ty = cx.ty.option_of(ty, crate::hir::Nothing::Undefined);
    }
    FieldInfo {
        name: cx.member_key(env.module, &f.name),
        ty,
        declared,
        span: f.name.span,
        readonly: f.readonly,
        optional: f.optional,
        has_default: f.default.is_some() || f.optional,
        default: None,
        default_throws: vec![],
        private_to: f.is_private.then_some(owner),
        weak,
        declared_only: f.declared_only && f.optional,
    }
}

/// A field of an interface: one declared again by a merged declaration
/// (`crate::interface_merge`) must have the same type, as in TypeScript (TS2717).
fn push_iface_field(cx: &mut Ctx, fields: &mut Vec<FieldInfo>, f: FieldInfo, iface: &str) {
    let Some(g) = fields.iter().find(|g| g.name == f.name) else {
        fields.push(f);
        return;
    };
    if g.ty == f.ty || cx.ty.has_error(g.ty) || cx.ty.has_error(f.ty) {
        return;
    }
    // An optional field's type already holds its `undefined`.
    let (first, here, span) = (cx.display(g.ty), cx.display(f.ty), g.span);
    cx.error(
        Diagnostic::error(
            format!(
                "subsequent declarations of `{}` in the interface `{iface}` must have the same type: it is `{first}`, but here `{here}`",
                f.name
            ),
            f.span,
        )
        .with_label(span, "the first declaration"),
    );
}

fn push_field(cx: &mut Ctx, fields: &mut Vec<FieldInfo>, f: FieldInfo) {
    if fields.iter().any(|g| g.name == f.name) {
        cx.err(
            format!("field `{}` is declared more than once", f.name),
            f.span,
        );
        return;
    }
    fields.push(f);
}

fn iface_shape(cx: &mut Ctx, d: DefId) {
    let info = cx.iface(d).expect("ICE: iface");
    let (decl, env) = (
        info.decl.get().expect("ICE: iface decl"),
        TyEnv::new(info.module, &info.generics.names),
    );
    let bounds = resolve_bounds(cx, &decl.generics, &env);
    let mut fields = vec![];
    for f in &decl.fields {
        let fi = field_info(cx, d, f, &env, WeakPlace::Other);
        push_iface_field(cx, &mut fields, fi, &decl.name.name);
    }
    let parents = decl
        .extends
        .iter()
        .filter_map(|t| iface_bound(cx, t, &env))
        .collect();
    let DefInfo::Iface(i) = &mut cx.info[d.0 as usize] else {
        unreachable!("ICE: iface")
    };
    i.generics.bounds = bounds.bounds;
    i.generics.constraints = bounds.constraints;
    i.fields = fields;
    i.parents = parents;
}

fn adt_shape(cx: &mut Ctx, d: DefId) {
    let info = cx.adt(d).expect("ICE: adt");
    let (decl, kind) = (info.decl.get().expect("ICE: adt decl"), info.kind);
    let env = TyEnv::new(info.module, &info.generics.names);
    let bounds = resolve_bounds(cx, &decl.generics, &env);
    let mut fields = vec![];
    // A declared `struct` is an immutable value (#641): every field is readonly, with or
    // without the modifier.
    let value = kind == AdtKind::Struct && !cx.place_struct(d);
    let place = match kind {
        AdtKind::Class => WeakPlace::ClassField,
        _ => WeakPlace::Other,
    };
    for f in decl.fields.iter().filter(|f| !f.is_static) {
        let mut fi = field_info(cx, d, f, &env, place);
        // A C struct is a value too: changing one makes a new one (c_struct.rs).
        fi.readonly |= value || decl.c_struct;
        push_field(cx, &mut fields, fi);
    }
    if kind == AdtKind::Class {
        let flags = super::set_flags::flags(cx, d, decl, &fields);
        fields.extend(flags);
    }
    let base = decl
        .extends
        .as_ref()
        .and_then(|t| base_class(cx, t, kind, &env));
    let implements = decl
        .implements
        .iter()
        .filter_map(|t| iface_bound(cx, t, &env))
        .collect();
    let a = cx.adt_mut(d);
    a.generics.bounds = bounds.bounds;
    a.generics.constraints = bounds.constraints;
    a.fields = fields;
    a.base = base;
    a.implements = implements;
}

/// The class an `extends` clause names, if it may be extended.
fn base_class(cx: &mut Ctx, t: &ast::TypeExpr, kind: AdtKind, env: &TyEnv) -> Option<TyId> {
    let bt = cx.resolve_type(t, env);
    let bt = cx.viewed_class(bt);
    if kind != AdtKind::Class {
        cx.err("only classes can `extends` another class", t.span);
        return None;
    }
    let Some((bd, _)) = cx.class_of(bt) else {
        if matches!(cx.ty.kind(bt), TyKind::Array(_)) {
            cx.error(
                Diagnostic::error("`Array` cannot be extended yet", t.span)
                    .with_note("use a class with an array field instead"),
            );
        } else if bt != cx.ty.error {
            let tn = cx.display(bt);
            cx.err(
                format!("`{tn}` is not a class; a class can only extend a class"),
                t.span,
            );
        }
        return None;
    };
    // Their values only come from the runtime or the compiler (a record with every key, a
    // generator's state), which a subclass's constructor would bypass.
    for sealed in ["Record", "Generator", "AsyncGenerator"] {
        if cx.prelude_adt(sealed) == Some(bd) {
            let a = if sealed.starts_with('A') { "an" } else { "a" };
            cx.error(
                Diagnostic::error(format!("`{sealed}` cannot be extended"), t.span).with_note(
                    format!("use composition instead: a class with {a} `{sealed}` field"),
                ),
            );
            return None;
        }
    }
    let private_ctor = cx
        .adt(bd)
        .and_then(|a| a.decl.get())
        .is_some_and(|d| d.ctor_visibility == ast::CtorVisibility::Private);
    if private_ctor {
        let name = cx.adt(bd).map(|a| a.name.clone()).unwrap_or_default();
        cx.error(
            Diagnostic::error(
                format!("cannot extend `{name}`: its constructor is private"),
                t.span,
            )
            .with_note(format!("use composition: a class with a `{name}` field")),
        );
        return None;
    }
    Some(bt)
}

/// Is `decl` a string enum: has a member a string value?
pub(crate) fn is_string_enum(decl: &ast::EnumDecl) -> bool {
    decl.variants.iter().any(|v| {
        v.discriminant
            .as_ref()
            .is_some_and(|e| const_str(e).is_some())
    })
}

fn enum_shape(cx: &mut Ctx, d: DefId) {
    let info = cx.enum_info(d).expect("ICE: enum");
    let decl = info.decl.expect("ICE: enum decl");
    let is_string = super::enum_values::is_string_enum(decl);
    let values = super::enum_values::enum_values(decl);
    let mut variants: Vec<VariantInfo> = vec![];
    let mut next = 0i64;
    for (v, value) in decl.variants.iter().zip(values) {
        let (disc, str_value) = if is_string {
            (variants.len() as i64, string_member(cx, v))
        } else {
            (numeric_member(cx, v, value, next), None)
        };
        if variants.iter().any(|w| w.name == v.name.name) {
            cx.err(
                format!("variant `{}` is declared more than once", v.name.name),
                v.name.span,
            );
            continue;
        }
        if !is_string && variants.iter().any(|w| w.discriminant == disc) {
            cx.err(
                format!("discriminant value `{disc}` is assigned more than once"),
                v.span,
            );
        }
        variants.push(VariantInfo {
            name: v.name.name.clone(),
            payload: vec![],
            discriminant: disc,
            str_value,
        });
        next = disc.wrapping_add(1);
    }
    let DefInfo::Enum(e) = &mut cx.info[d.0 as usize] else {
        unreachable!("ICE: enum")
    };
    e.variants = variants;
}

/// Discriminant of a member of a numeric enum with this `value` (`next` when it has none).
fn numeric_member(cx: &mut Ctx, v: &ast::Variant, value: Option<i64>, next: i64) -> i64 {
    if let (Some(e), None) = (&v.discriminant, value) {
        cx.err(
            "enum discriminants must be integers: a number, or a constant expression of numbers and the members before",
            e.span,
        );
    }
    value.unwrap_or(next)
}

/// Value of a member of a string enum: every member needs a string literal initializer.
fn string_member(cx: &mut Ctx, v: &ast::Variant) -> Option<String> {
    let s = v.discriminant.as_ref().and_then(const_str);
    if s.is_none() {
        cx.err(
            format!(
                "member `{}` of a string enum needs a string value (`{} = \"...\"`)",
                v.name.name, v.name.name
            ),
            v.span,
        );
    }
    s
}

/// `"UP"`, `("UP")`, `"U" + "P"`.
pub(crate) fn const_str(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(s.clone()),
        ast::ExprKind::Paren(x) => const_str(x),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::Add,
            lhs,
            rhs,
        } => Some(const_str(lhs)? + &const_str(rhs)?),
        _ => None,
    }
}

/// Prefix a class's fields with its base class's (substituted) fields, base classes first.
fn layout_fields(cx: &mut Ctx, d: DefId, stack: &mut Vec<DefId>) {
    if cx.laid_out.contains(&d) {
        return;
    }
    let Some(base) = cx.adt(d).and_then(|a| a.base) else {
        cx.laid_out.insert(d);
        return;
    };
    let (bd, bargs) = cx.class_of(base).expect("ICE: base is a class");
    if stack.contains(&bd) || bd == d {
        let span = cx.adt(d).map_or(Span::DUMMY, |a| a.span);
        cx.err("class inheritance cycle", span);
        cx.adt_mut(d).base = None;
        cx.laid_out.insert(d);
        return;
    }
    stack.push(d);
    layout_fields(cx, bd, stack);
    stack.pop();
    let inherited: Vec<FieldInfo> = cx.adt(bd).map(|b| b.fields.clone()).unwrap_or_default();
    let mut all = vec![];
    for mut f in inherited {
        f.ty = cx.subst(f.ty, &bargs);
        f.declared = cx.subst(f.declared, &bargs);
        all.push(f);
    }
    let start = all.len();
    let own = std::mem::take(&mut cx.adt_mut(d).fields);
    let error_class = all.iter().any(|g| cx.plain_private(g.private_to, &g.name));
    let mut redefined = vec![];
    for f in own {
        // `name` of an error class is `Error`'s accessor (assignments go through it). A declaration
        // with an initializer (`name = "AppError"`) sets it with the class's other initializers, and
        // one without (`name: string;`) adds the property there, for the constructor to assign.
        if error_class && f.name == "name" {
            let text = matches!(cx.ty.kind(f.declared), TyKind::Str | TyKind::Literal(_));
            if !f.optional && (f.has_default || text) {
                let i = all
                    .iter()
                    .position(|g| g.name == "#name" && cx.plain_private(g.private_to, &g.name))
                    .expect("ICE: error class without `#name`");
                redefined.push(crate::defs::Redefined {
                    field: i,
                    at: all.len(),
                    name: f.name.clone(),
                    init: None,
                    throws: vec![],
                });
            } else if !f.has_default && !text {
                cx.err("`name` is inherited from `Error` as a `string`", f.span);
            }
            continue;
        }
        // A subclass's `#x` is a field of its own next to the base class's (ES private names).
        let private_name = f.name.starts_with(ast::PRIVATE_NAME_PREFIX);
        let inherited = (!private_name)
            .then(|| all.iter().position(|g: &FieldInfo| g.name == f.name))
            .flatten();
        if let Some(i) = inherited {
            // Declared again with the same type and an initializer (`x: number = 2`): the
            // inherited field, which this class's initializer sets in its turn, as in JS.
            let g = &all[i];
            // One field with two written types: what either takes, both do (`Promise<T>`, a
            // function type written without `throws`).
            let sites = (
                cx.decl_site(f.span, f.declared),
                cx.decl_site(g.span, g.declared),
            );
            if let (Some(a), Some(b)) = sites {
                cx.site_flow(a, b);
                cx.site_flow(b, a);
            }
            // Equal but for what the functions in them throw is one type (`Ctx::same_ty`).
            let same = cx.same_ty(f.declared, g.declared);
            if f.has_default
                && !f.optional
                && !g.optional
                && g.private_to.is_none()
                && f.private_to.is_none()
                && same
            {
                redefined.push(crate::defs::Redefined {
                    field: i,
                    at: all.len(),
                    name: f.name.clone(),
                    init: None,
                    throws: vec![],
                });
                continue;
            }
            // `constructor(public n: number)`: the constructor sets the inherited field.
            if same
                && g.private_to.is_none()
                && f.private_to.is_none()
                && is_param_property(cx, d, f.span)
            {
                // JavaScript defines the field first, without a value: an error's `message` is
                // then one of its keys, as with an initializer (velt_vir `error_keys.rs`).
                if error_class && f.name == "message" {
                    redefined.push(crate::defs::Redefined {
                        field: i,
                        at: start,
                        name: f.name.clone(),
                        init: Some(crate::hir::Expr {
                            kind: crate::hir::ExprKind::Lit(crate::hir::Lit::Str(String::new())),
                            ty: f.ty,
                            span: f.span,
                        }),
                        throws: vec![],
                    });
                }
                continue;
            }
            let base_ty = cx.display(g.declared);
            cx.error(
                Diagnostic::error(
                    format!("field `{}` is already declared in a base class", f.name),
                    f.span,
                )
                .with_note(format!(
                    "a subclass may give it an initializer of its own when it declares it as the base class does: `{}: {base_ty} = ...`",
                    f.name
                )),
            );
            continue;
        }
        all.push(f);
    }
    let a = cx.adt_mut(d);
    a.fields = all;
    a.own_fields_start = start;
    a.redefined = redefined;
    cx.laid_out.insert(d);
}

/// Is the field named at `span` one a parameter of class `d`'s constructor declares (the name is the
/// parameter's)?
fn is_param_property(cx: &Ctx, d: DefId, span: Span) -> bool {
    let decl = cx.adt(d).and_then(|a| a.decl.get());
    let ctor = decl.and_then(|t| t.constructor.as_ref());
    ctor.is_some_and(|c| c.sig.params.iter().any(|p| p.name.span == span))
}

/// Type of a type definition applied to its own generic params (`Stack<T>` inside `Stack`).
pub(crate) fn self_type(cx: &mut Ctx, d: DefId, n: usize) -> TyId {
    let mut args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
    cx.error_param_args(crate::type_defaults::DefaultsOf::Def(d), &mut args);
    cx.ty.intern(TyKind::Adt(d, args))
}
