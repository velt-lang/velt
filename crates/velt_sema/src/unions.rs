//! Union types `A | B | C` (https://veltlang.com/docs/reference/types/ "Union types", hir_encodings.md): each distinct
//! member set is a compiler-generated enum (`EnumDef::is_union`) with one single-payload variant
//! per member.
//!
//! Canonical form: nested unions and `| null` are flattened, members deduplicated, `never`
//! dropped and sorted (concrete types first, then by `Ctx::canon_key`, a spelling that is the
//! same in every program), so `A | B` and `B | A` are the same type. A single non-null member is that type itself (`T | null` stays `Option<T>`);
//! `null` together with several members is `Option<union>`. Like anonymous object types, the enum
//! is generic over the type parameters its members mention (renumbered by first occurrence).

use rustc_hash::FxHashMap;

use velt_common::Span;
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::defs::{DefInfo, EnumInfo, Generics, VariantInfo};
use crate::hir::{DefId, Nothing, TyId, TyKind};
use crate::resolve::TyEnv;
use crate::types::collect_params;

/// The JS `typeof` tags Velt supports, in the order used by diagnostics.
pub(crate) const TYPEOF_TAGS: [&str; 8] = [
    "string",
    "number",
    "bigint",
    "boolean",
    "symbol",
    "object",
    "function",
    "undefined",
];

impl Ctx<'_> {
    /// A union with an `object` or `Function` member (issue #926) is a dynamic type, which
    /// holds `null` / `undefined` itself: `Function` when every other member is a function,
    /// `object` when every one is an object, else `unknown` (`string | Function`), whose values
    /// are narrowed with `typeof` before use.
    fn narrow_dynamic_union(&mut self, flat: &[TyId]) -> Option<TyId> {
        use crate::any::Dynamic;
        let defs = self.any?;
        let narrow: Vec<Dynamic> = flat
            .iter()
            .filter_map(|t| self.dynamic(*t))
            .filter(|d| matches!(d, Dynamic::Object | Dynamic::Function))
            .collect();
        if narrow.is_empty() {
            return None;
        }
        let (unit, never) = (self.ty.unit, self.ty.never);
        let rest: Vec<TyId> = flat
            .iter()
            .copied()
            .filter(|t| self.dynamic(*t).is_none() && *t != unit && *t != never)
            .collect();
        let iface = if narrow.iter().all(|d| *d == Dynamic::Function)
            && rest.iter().all(|t| self.is_function_ty(*t))
        {
            defs.function
        } else if rest.iter().all(|t| self.is_object_ty(*t)) {
            defs.object
        } else {
            defs.unknown
        };
        Some(self.ty.intern(TyKind::Dyn(iface, vec![])))
    }

    /// The canonical type of the union of `members` (plus `null` when `nullable`); reports
    /// invalid members at `span` and returns `Error` for them.
    pub fn union_of(&mut self, members: &[TyId], nullable: bool, span: Span) -> TyId {
        self.union_with(members, nullable.then_some(Nothing::Null), span)
    }

    /// The union of `members` where an enum stays apart from the `string` or `number` beside it.
    pub(crate) fn union_keeping_enums(&mut self, members: &[TyId]) -> TyId {
        self.keeping_enums(|cx| cx.union_of(members, false, Span::DUMMY))
    }

    /// `f`, where an enum in a union stays apart from the `string` or `number` beside it. The
    /// union of a generic union's members at its arguments is made so: `T | string` at `T = Kind`
    /// stays a union, as lowering's variant holds the enum's member. Two of its values compare as
    /// strings (velt_vir `glue/eq_strings.rs`).
    pub(crate) fn keeping_enums<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.type_level.keeps_enums, true);
        let r = f(self);
        self.type_level.keeps_enums = outer;
        r
    }

    /// The bound or error type `written`, resolved to `ty`, with the enums that a union reduces to
    /// their `string` or `number`: at `T extends Kind | string` a type argument `Kind` is a type of
    /// its own, and `throws Kind | string` throws either (`error_union`).
    pub(crate) fn with_enum_members(
        &mut self,
        ty: TyId,
        written: &ast::TypeExpr,
        env: &TyEnv,
    ) -> TyId {
        let core = self.ty.core(ty).unwrap_or(ty);
        let parts = (self.union_members(core)).unwrap_or_else(|| vec![core]);
        let bases = [self.ty.str_, self.ty.f64];
        if is_primitive_name(written) || !parts.iter().any(|p| bases.contains(p)) {
            return ty;
        }
        self.keeping_enums(|cx| cx.resolve_type(written, env))
    }

    /// The written error type `t` (`throws E`, `Promise<T, E>`).
    pub(crate) fn resolve_error(&mut self, t: &ast::TypeExpr, env: &TyEnv) -> TyId {
        let e = self.resolve_type(t, env);
        self.no_void_error(e, t.span);
        self.with_enum_members(e, t, env)
    }

    /// `members | nothing`: `nothing` is the `null` / `undefined` the union allows besides the
    /// members' own (`None`: none).
    pub fn union_with(&mut self, members: &[TyId], nothing: Option<Nothing>, span: Span) -> TyId {
        let mut flat = vec![];
        let mut nothing = nothing;
        for &m in members {
            self.flatten_member(m, &mut flat, &mut nothing);
        }
        if flat.contains(&self.ty.error) {
            return self.ty.error;
        }
        // As in TypeScript, a union with `any` is `any` and one with `unknown` is `unknown`
        // (`any | null` too: the dynamic value holds `null` itself; crate::any).
        for d in [crate::any::Dynamic::Any, crate::any::Dynamic::Unknown] {
            if let Some(&t) = flat.iter().find(|t| self.dynamic(**t) == Some(d)) {
                return t;
            }
        }
        if let Some(t) = self.narrow_dynamic_union(&flat) {
            // `object | undefined` (or `| null`) keeps its nothing apart, so a plain `object`
            // takes no nothing while `object | undefined` takes `T | undefined` (#2144).
            return match nothing {
                Some(n) if self.dynamic(t) == Some(crate::any::Dynamic::Object) => {
                    self.ty.option_of(t, n)
                }
                _ => t,
            };
        }
        // `T | void` is `T | undefined`: a `void` function's value is `undefined` (issue #930).
        let unit = self.ty.unit;
        if flat.contains(&unit) {
            self.writes_undefined = true;
            flat.retain(|t| *t != unit);
            nothing = Some(nothing.map_or(Nothing::Undefined, |n| n.join(Nothing::Undefined)));
        }
        let never = self.ty.never;
        flat.retain(|t| *t != never);
        let of = members;
        // `Kind | string` is `string`, as in TypeScript: an enum's members are strings or numbers.
        for base in [self.ty.str_, self.ty.f64] {
            if flat.contains(&base) && !self.type_level.keeps_enums {
                flat.retain(|t| self.enum_base(*t) != Some(base));
            }
        }
        let mut members: Vec<TyId> = vec![];
        for t in flat {
            if !members.contains(&t) && !self.err_var_twin(t, &members) {
                members.push(t);
            }
        }
        self.fewest_left_out(&mut members);
        if let Some(u) = self.open_union(of, &members) {
            return match nothing {
                Some(n) => self.ty.option_of(u, n),
                None => u,
            };
        }
        let written = members.clone();
        let members = self.union_order(members);
        let core = match members.len() {
            0 if nothing == Some(Nothing::Null) => return self.ty.null_alone(),
            0 if nothing == Some(Nothing::Undefined) => return self.ty.undefined(),
            0 if nothing.is_some() => return self.ty.option_of(never, Nothing::Both),
            0 => return never,
            1 => members[0],
            _ => {
                let u = self.union_enum(&members);
                self.note_union_written(u, written, span);
                u
            }
        };
        match nothing {
            Some(n) => self.ty.option_of(core, n),
            None => core,
        }
    }

    /// Of the function types in `members` that differ only in a parameter that may be left out
    /// (`(a, b?) => R` and `(a, b) => R`), the one where it may not: every value of the other is one
    /// of it too, and a call of the union has to pass it anyway, as in TypeScript (#6766).
    fn fewest_left_out(&mut self, members: &mut Vec<TyId>) {
        if (members.iter())
            .filter(|t| matches!(self.ty.kind(**t), TyKind::FnPtr { .. }))
            .count()
            < 2
        {
            return;
        }
        let all = members.clone();
        members.retain(|&t| !all.iter().any(|&o| self.takes_less(t, o)));
    }

    /// Is function type `t` the function type `o` but for parameters it may be called without?
    fn takes_less(&self, t: TyId, o: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            },
            TyKind::FnPtr {
                params: op,
                ret: or,
                throws: ot,
                rest: orest,
            },
        ) = (self.ty.kind(t), self.ty.kind(o))
        else {
            return false;
        };
        t != o
            && (ret, throws, rest, params.len()) == (or, ot, orest, op.len())
            && (params.iter().zip(op))
                .all(|(a, b)| a == b || crate::body::defaults::undefined_only(self, *a) == Some(*b))
    }

    /// `members` in the order a union's variants have: by a spelling that is the same in every
    /// program (`canon_key`), so it doesn't depend on what the program interned first (#2943). A
    /// member with an error-set variable sorts as the type it stands for (`VarSets::order_key`).
    pub(crate) fn union_order(&mut self, members: Vec<TyId>) -> Vec<TyId> {
        let mut keyed: Vec<(bool, std::rc::Rc<str>, u32, TyId)> = (members.iter())
            .map(|t| {
                let rep = TyId(self.fn_sites.var_sets.order_key(*t));
                (has_params(&self.ty, *t), self.canon_key(rep), t.0, *t)
            })
            .collect();
        keyed.sort();
        keyed.into_iter().map(|k| k.3).collect()
    }

    /// Is `t` one of `members` but for the error-set variables both hold (`(() => void) | (() =>
    /// void)`, each written function type with a variable of its own)? Then the variables are
    /// one set and `t` is that member: as two members, they would become one type once the sets
    /// are solved, after values were made as one or the other, and a value of the function type
    /// would be taken for the union itself, which is that type but for its variables (#5041).
    /// Variables themselves stay apart: an error union `V | W` is the errors of two sites, which
    /// are solved each on its own.
    fn err_var_twin(&mut self, t: TyId, members: &[TyId]) -> bool {
        if !self.fn_sites.use_vars || self.is_err_var(t) || !self.mentions_err_var(t) {
            return false;
        }
        (members.iter())
            .any(|&m| !self.is_err_var(m) && self.mentions_err_var(m) && self.unify_err_vars(t, m))
    }

    /// Union `u` was written at `span` with its members in the order of `written`. Kept for a
    /// union without type parameters, in whatever order the spelling writes them: a declaration
    /// of the program (an alias's body, a class's or interface's field: `Ctx::decl_spelling`)
    /// wins over any other spelling, and among spellings of one kind the first in source order
    /// (module path, then offset) does. So a body's own spelling (`const x: "b" | "a"`) counts
    /// only for a union no declaration spells (one written inline, `JSON.parse<{ k: "b" | "a"
    /// }>`, or in a signature), and neither std's spellings nor the order spellings are checked
    /// in change it. It is what a message listing the union's values shows
    /// (`ModelType::arm_order`; std's JSON `choicesExpected`, #5081); the variants keep their
    /// order, the same in every program.
    fn note_union_written(&mut self, u: TyId, written: Vec<TyId>, span: Span) {
        let TyKind::Adt(d, args) = self.ty.kind(u) else {
            return;
        };
        if !args.is_empty() || span == Span::DUMMY {
            return;
        }
        let d = *d;
        let Some(m) = (self.modules.iter()).find(|m| m.file == span.file && !m.is_std) else {
            return;
        };
        // A declaration first (`false` sorts before `true`), then by place.
        let key = (self.decl_spelling == 0, m.path.as_str(), span.lo);
        let kept = self.union_written.get(&d);
        if kept.is_some_and(|(other, p, lo, _)| (*other, p.as_str(), *lo) <= key) {
            return;
        }
        let path = m.path.clone();
        let other = self.decl_spelling == 0;
        self.union_written
            .insert(d, (other, path, span.lo, written));
    }

    fn flatten_member(&mut self, t: TyId, out: &mut Vec<TyId>, nothing: &mut Option<Nothing>) {
        if let TyKind::Option(p, n) = *self.ty.kind(t) {
            *nothing = Some(nothing.map_or(n, |m| m.join(n)));
            return self.flatten_member(p, out, nothing);
        }
        match self.union_members(t) {
            Some(ms) => {
                self.type_level.open_union |= ms.is_empty();
                out.extend(ms);
            }
            None => out.push(t),
        }
    }

    /// What the values of the declared enum `t` are: `string` or `number` (`f64`). `None` for
    /// another type. Asked while the enum's members may not be collected yet (`Kind | string` in
    /// an interface before it), so by its declaration then.
    pub(crate) fn enum_base(&self, t: TyId) -> Option<TyId> {
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        let e = self.enum_info(*d).filter(|e| !e.is_union)?;
        let string = match (e.variants.is_empty(), e.decl) {
            (true, Some(decl)) => crate::collect::is_string_enum(decl),
            _ => e.variants.iter().any(|v| v.str_value.is_some()),
        };
        Some(if string { self.ty.str_ } else { self.ty.f64 })
    }

    /// `(union enum, type args)` if `t` is a union type.
    pub fn union_def(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.ty.kind(t) {
            TyKind::Adt(d, args) if self.enum_info(*d).is_some_and(|e| e.is_union) => {
                Some((*d, args.clone()))
            }
            _ => None,
        }
    }

    /// Member types of union type `t` in variant order (`None` if `t` is not a union).
    pub fn union_members(&mut self, t: TyId) -> Option<Vec<TyId>> {
        let (d, args) = self.union_def(t)?;
        let payloads: Vec<TyId> = self
            .enum_info(d)?
            .variants
            .iter()
            .map(|v| v.payload[0])
            .collect();
        Some(payloads.into_iter().map(|p| self.subst(p, &args)).collect())
    }

    /// Is `t` velt/math's `BigInt`, which the type `bigint` names?
    pub fn is_bigint_ty(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Adt(d, _) => self
                .adt(*d)
                .is_some_and(|a| a.qual_name == velt_common::std_item!(math_bigint, "BigInt")),
            _ => false,
        }
    }

    /// The type `bigint`: velt/math's `BigInt` where its module is loaded, else `never` (no
    /// value is one there).
    pub(crate) fn bigint_type(&mut self) -> TyId {
        match self.std_def(velt_common::std_item!(math_bigint, "BigInt")) {
            Some(Item::Def(d)) if self.adt(d).is_some() => self.ty.intern(TyKind::Adt(d, vec![])),
            _ => self.ty.bigint(),
        }
    }

    /// What JS `typeof` answers for a (non-null) value of type `t`: every number type is
    /// `"number"`, closures and overloaded functions' values `"function"`, classes / structs / arrays / maps / … `"object"`.
    pub fn typeof_tag(&self, t: TyId) -> &'static str {
        if let Some(base) = self.brand_base(t) {
            return self.typeof_tag(base);
        }
        if self.is_callable_object(t)
            || self.ctor_sig_own(t).is_some()
            || self.is_generic_fn(t)
            || self.is_overload_set(t)
        {
            return "function";
        }
        if self.is_bigint_ty(t) {
            return "bigint";
        }
        if let Some(base) = self.enum_base(t) {
            return if base == self.ty.str_ {
                "string"
            } else {
                "number"
            };
        }
        match self.ty.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) => "number",
            TyKind::Str => "string",
            TyKind::Bool => "boolean",
            TyKind::Symbol => "symbol",
            TyKind::FnPtr { .. } | TyKind::Closure(_) => "function",
            TyKind::Unit => "undefined",
            TyKind::Literal(v) => match v {
                crate::hir::LitValue::Str(_) => "string",
                crate::hir::LitValue::Bool(_) => "boolean",
                _ => "number",
            },
            _ => "object",
        }
    }

    /// Is `t` an instance type of class `class` or of one of its subclasses?
    pub fn is_instance_of(&self, t: TyId, class: DefId) -> bool {
        let mut cur = self.class_of(t).map(|(d, _)| d);
        for _ in 0..64 {
            match cur {
                Some(d) if d == class => return true,
                Some(d) => {
                    cur = self
                        .adt(d)
                        .and_then(|a| a.base)
                        .and_then(|b| self.class_of(b))
                        .map(|(d, _)| d)
                }
                None => return false,
            }
        }
        false
    }

    /// The union enum over canonical (sorted, distinct) `members`, applied to their params.
    fn union_enum(&mut self, members: &[TyId]) -> TyId {
        let mut params: Vec<u32> = vec![];
        for m in members {
            collect_params(&self.ty, *m, &mut params);
        }
        let renumber: FxHashMap<u32, TyId> = params
            .iter()
            .enumerate()
            .map(|(i, p)| (*p, self.ty.param(i as u32)))
            .collect();
        let norm: Vec<TyId> = members
            .iter()
            .map(|t| {
                self.ty.map(*t, &mut |k| match k {
                    TyKind::Param(i) => renumber.get(i).copied(),
                    _ => None,
                })
            })
            .collect();
        let args: Vec<TyId> = params.iter().map(|p| self.ty.param(*p)).collect();
        let d = match self.unions.get(&norm) {
            Some(d) => *d,
            None => self.new_union_def(norm, params.len()),
        };
        self.ty.intern(TyKind::Adt(d, args))
    }

    fn new_union_def(&mut self, norm: Vec<TyId>, n: usize) -> DefId {
        let mut generics = Generics::default();
        for i in 0..n {
            generics.push(&format!("T{i}"));
        }
        let saved = std::mem::replace(&mut self.display_params, generics.names.clone());
        let names: Vec<String> = norm.iter().map(|t| self.display(*t)).collect();
        self.display_params = saved;
        let name = names.join(" | ");
        let variants = names
            .into_iter()
            .zip(&norm)
            .enumerate()
            .map(|(i, (name, t))| VariantInfo {
                name,
                payload: vec![*t],
                discriminant: i as i64,
                str_value: None,
            })
            .collect();
        let info = EnumInfo {
            name: name.clone(),
            qual_name: name,
            span: Span::DUMMY,
            generics,
            variants,
            is_union: true,
            decl: None,
        };
        let d = self.alloc_def(Span::DUMMY, DefInfo::Enum(Box::new(info)));
        self.unions.insert(norm, d);
        d
    }

    /// Put the variants of union def `d` (without type parameters) in the order of `order`,
    /// when they are exactly its members (`throws::vars`: a union re-interned after solving).
    pub(crate) fn reorder_union_def(&mut self, d: DefId, order: &[TyId]) {
        let names: Vec<String> = order.iter().map(|t| self.display(*t)).collect();
        let DefInfo::Enum(e) = &mut self.info[d.0 as usize] else {
            return;
        };
        if e.variants.len() != order.len()
            || !(e.variants.iter()).all(|v| order.contains(&v.payload[0]))
        {
            return;
        }
        e.variants = (names.into_iter().zip(order).enumerate())
            .map(|(i, (name, t))| VariantInfo {
                name,
                payload: vec![*t],
                discriminant: i as i64,
                str_value: None,
            })
            .collect();
        let name = (e.variants.iter().map(|v| v.name.as_str()))
            .collect::<Vec<_>>()
            .join(" | ");
        e.qual_name = name.clone();
        e.name = name;
    }

    /// `A | B` for diagnostics: the members of union `d` applied to `args` (which mention the
    /// parameters in scope, named `params`).
    pub(crate) fn display_union(&self, d: DefId, args: &[TyId], params: &[String]) -> String {
        let Some(e) = self.enum_info(d) else {
            return "unknown".into();
        };
        let names: Vec<String> = args.iter().map(|a| self.display_in(*a, params)).collect();
        // Error-set variables are shown as written: not at all (`throws::vars`).
        let shown = |v: &&crate::defs::VariantInfo| !self.is_err_var(v.payload[0]);
        let members: Vec<TyId> = (e.variants.iter().filter(shown))
            .map(|v| v.payload[0])
            .collect();
        let mut parts: Vec<String> = (members.iter())
            .map(|t| self.display_applied(*t, &names))
            .collect();
        // The members of a recursive alias shown by its name: once.
        if self.in_recursive_member() {
            let mut seen = rustc_hash::FxHashSet::default();
            parts.retain(|p| seen.insert(p.clone()));
        }
        // A union of named types (an error set: `RangeError | TypeError`) is shown sorted by
        // name, so the same type reads the same from every entry file.
        if members.iter().all(|t| self.is_named_ty(*t)) {
            parts.sort();
        }
        if parts.is_empty() {
            return "never".into();
        }
        parts.join(" | ")
    }

    /// A class, interface or enum, which diagnostics show by its name.
    fn is_named_ty(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Dyn(..) => true,
            TyKind::Adt(d, _) => match &self.info[d.0 as usize] {
                DefInfo::Adt(a) => a.kind != crate::hir::AdtKind::Anon,
                DefInfo::Enum(e) => !e.is_union,
                _ => false,
            },
            _ => false,
        }
    }

    /// Display `t` with `Param(i)` named `names[i]`, parenthesizing arrays of parameters.
    fn display_applied(&self, t: TyId, names: &[String]) -> String {
        match self.ty.kind(t) {
            TyKind::Array(e) if has_params(&self.ty, *e) => {
                format!("({})[]", self.display_applied(*e, names))
            }
            _ => self.display_in(t, names),
        }
    }
}

fn has_params(ty: &crate::types::Types, t: TyId) -> bool {
    let mut ps = vec![];
    collect_params(ty, t, &mut ps);
    !ps.is_empty()
}

/// Does the static type `t` fix the run-time `typeof` of its values? Not for `object`,
/// `Function`, `any` / `unknown` or an interface value (which may hold a function), a type
/// parameter (any instantiation), an enum (a number or a string) or a deferred type.
pub(crate) fn typeof_exact(cx: &Ctx, t: TyId) -> bool {
    let t = cx.brand_base(t).unwrap_or(t);
    match cx.ty.kind(t) {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Str
        | TyKind::Bool
        | TyKind::Symbol
        | TyKind::Literal(_)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Array(_)
        | TyKind::Tuple(_)
        | TyKind::Map(..)
        | TyKind::Promise(..) => true,
        TyKind::Adt(d, _) => cx.adt(*d).is_some(),
        _ => false,
    }
}

/// Is `t` written `string` or `number`?
pub(crate) fn is_primitive_name(t: &velt_syntax::ast::TypeExpr) -> bool {
    let velt_syntax::ast::TypeExprKind::Named { path, args } = &t.kind else {
        return false;
    };
    let named = matches!(&path[..], [p] if matches!(p.name.as_str(), "string" | "number"));
    named && args.is_empty()
}
