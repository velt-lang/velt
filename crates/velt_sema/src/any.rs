//! `any` and `unknown`, the dynamic value (issue #924, design note on #823; hir_encodings.md
//! "any and unknown").
//!
//! Both are interfaces of the prelude (`std/prelude/dynamic.velt`) that every type implements
//! through one generic implementation sema adds here (`Program::any_impl`, `impl<T> any for
//! T` with no methods). A value converted to either is an interface value (`ToDyn`): the
//! value, boxed unless it is a class instance or a counted object, and the interface table
//! of its concrete type, which is its type descriptor. Both types share it, so converting
//! between them changes nothing at run time. `T | null` and unions are unpacked when they are
//! boxed: a dynamic value always holds one concrete type, and `null` / `undefined` hold the
//! nothing of `boolean | null` / `boolean | undefined`.
//!
//! `object` and `Function` (issue #926) are two more interfaces of the prelude with the same
//! representation: the dynamic value restricted to non-primitive values and to functions. Only
//! such values convert to them (`Ctx::is_object_ty`, `is_function_ty`), so `T extends object`
//! tells objects from primitives; they convert to `any` / `unknown` as they are.

use crate::any_defaults::iface_methods;
use crate::ctx::Ctx;
use rustc_hash::FxHashMap;

use crate::defs::{is_private_key, is_setter_key, key_member_name};
use crate::hir::{DefId, DynMember, DynMemberKind, ImplDef, Nothing, TyId, TyKind};

/// The prelude's dynamic interfaces and their implementation (`Ctx::any`): `any` / `unknown`
/// and the implementation every type has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AnyDefs {
    pub any: DefId,
    pub unknown: DefId,
    /// TypeScript's `object`: a dynamic value that holds no primitive.
    pub object: DefId,
    /// TypeScript's `Function`: a dynamic value that holds a function.
    pub function: DefId,
    /// Index of `impl<T> any for T` in `Ctx::impls`, added when a value is first converted
    /// to `any` or `unknown` ([`Ctx::any_impl`]): a program without them is unchanged.
    pub imp: Option<u32>,
    /// A member of an `any` is read or called somewhere (`Program::dyn_members`).
    pub members: bool,
    /// User code puts a class instance with a text method in an `any`, and calls `concat` on a
    /// string or an `any`: std writes the values that takes as `String(x)` does, calling the
    /// instance's `toString()` through `any`. Both make `members` (`Ctx::note_text_use`).
    pub held_text: bool,
    pub concat: bool,
}

/// Which dynamic type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dynamic {
    Any,
    Unknown,
    /// `object`: members need narrowing first, as on an `unknown`.
    Object,
    /// `Function`: calls go through the descriptor, as on an `any`.
    Function,
}

impl Dynamic {
    /// The name of the type, as written.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Dynamic::Any => "any",
            Dynamic::Unknown => "unknown",
            Dynamic::Object => "object",
            Dynamic::Function => "Function",
        }
    }

    /// The article before the name (`an any`, `a Function`).
    pub(crate) fn article(self) -> &'static str {
        match self {
            Dynamic::Function => "a",
            _ => "an",
        }
    }
}

/// After the declarations: find the prelude's dynamic interfaces.
pub(crate) fn add_impl(cx: &mut Ctx) {
    let (Some(any), Some(unknown)) = (cx.prelude_iface("any"), cx.prelude_iface("unknown")) else {
        return;
    };
    let (Some(object), Some(function)) = (cx.prelude_iface("object"), cx.prelude_iface("Function"))
    else {
        return;
    };
    cx.any = Some(AnyDefs {
        any,
        unknown,
        object,
        function,
        imp: None,
        members: false,
        held_text: false,
        concat: false,
    });
    give_one_error(cx);
    if crate::throws::common::common().types {
        // What a call through a value throws is boxed as one.
        cx.any_impl();
    }
}

/// With one error type for all, the types made from now on have it (`TyTable::one_error`): once the
/// prelude is declared, or read back with std's unit, whose types have it already.
pub(crate) fn give_one_error(cx: &mut Ctx) {
    if crate::throws::common::common().types {
        cx.ty.table.one_error = cx.common_error();
        cx.ty.table.iterators = cx.iterator_defs();
    }
}

impl Ctx<'_> {
    /// The index of `impl<T> any for T`, added on first use.
    pub(crate) fn any_impl(&mut self) -> Option<u32> {
        let defs = self.any?;
        if let Some(i) = defs.imp {
            return Some(i);
        }
        let t = self.ty.intern(TyKind::Param(0));
        self.impls.push(ImplDef {
            ty: t,
            generics: 1,
            iface: defs.any,
            iface_args: vec![],
            methods: vec![],
        });
        let i = self.impls.len() as u32 - 1;
        self.any = Some(AnyDefs {
            imp: Some(i),
            ..defs
        });
        Some(i)
    }

    /// Are `a` and `b` one type but for `any` in one where the other has `unknown`, inside
    /// arrays, tuples, nullables, `Map`s, `Record`s, promises and function types
    /// (`Record<string, any>` and `Record<string, unknown>`)? The two hold the same value, laid
    /// out the same way, and each takes every value the other does, so a container of one is
    /// the container of the other, read and written in place. A type with other parts (a
    /// class or an interface at such arguments) is not: its members may depend on the argument.
    pub(crate) fn same_but_any_unknown(&self, a: TyId, b: TyId) -> bool {
        a != b && self.any_unknown_equal(a, b)
    }

    fn any_unknown_equal(&self, a: TyId, b: TyId) -> bool {
        if a == b {
            return true;
        }
        // A read-only array and a mutable one are not one type (#3061): a mutable container of
        // one would let a write reach the read-only array.
        if self.ty.is_readonly_array(a) != self.ty.is_readonly_array(b) {
            return false;
        }
        // Nor are tuples with array rests whose types by position differ, or one and an array.
        match (self.ty.array_rest_of(a), self.ty.array_rest_of(b)) {
            (None, None) => {}
            (Some((xs, x)), Some((ys, y))) => {
                return xs.len() == ys.len()
                    && self.any_unknown_equal(*x, *y)
                    && (xs.iter().zip(ys)).all(|(x, y)| self.any_unknown_equal(*x, *y));
            }
            _ => return false,
        }
        let top = |t: TyId| matches!(self.dynamic(t), Some(Dynamic::Any) | Some(Dynamic::Unknown));
        if top(a) && top(b) {
            return true;
        }
        let all = |xs: &[TyId], ys: &[TyId]| {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys)
                    .all(|(x, y)| self.any_unknown_equal(*x, *y))
        };
        match (self.ty.kind(a), self.ty.kind(b)) {
            (TyKind::Array(x), TyKind::Array(y)) => self.any_unknown_equal(*x, *y),
            (TyKind::Option(x, n), TyKind::Option(y, m)) => {
                n == m && self.any_unknown_equal(*x, *y)
            }
            (TyKind::Map(k, v), TyKind::Map(l, w))
            | (TyKind::Promise(k, v), TyKind::Promise(l, w)) => {
                self.any_unknown_equal(*k, *l) && self.any_unknown_equal(*v, *w)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => all(xs, ys),
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) => {
                d == e
                    && ["Record", "Map", "Set"]
                        .iter()
                        .any(|n| self.prelude_adt(n) == Some(*d))
                    && all(xs, ys)
            }
            (
                TyKind::FnPtr {
                    params: p,
                    ret: r,
                    throws: t,
                    rest: x,
                },
                TyKind::FnPtr {
                    params: q,
                    ret: s,
                    throws: u,
                    rest: y,
                },
            ) => x == y && t == u && all(p, q) && self.any_unknown_equal(*r, *s),
            _ => false,
        }
    }

    /// The type of an `infer` name that found nothing: `unknown`, as in TypeScript
    /// (`{} extends { __slots?: infer S } ? S : {}` is `unknown`); an error without the prelude.
    pub(crate) fn infer_found_nothing(&mut self, name: &str, span: velt_common::Span) -> TyId {
        if let Some(defs) = self.any {
            return self.ty.intern(TyKind::Dyn(defs.unknown, vec![]));
        }
        self.err(
            format!("`{name}` is inferred as `unknown` here, which is not supported yet (#934)"),
            span,
        );
        self.ty.error
    }

    /// The type `any`, with the prelude.
    pub(crate) fn any_type(&mut self) -> Option<TyId> {
        let any = self.any?.any;
        Some(self.ty.intern(TyKind::Dyn(any, vec![])))
    }

    /// Is `t` `any` or `unknown`?
    pub(crate) fn dynamic(&self, t: TyId) -> Option<Dynamic> {
        let defs = self.any?;
        match self.ty.kind(t) {
            TyKind::Dyn(d, _) if *d == defs.any => Some(Dynamic::Any),
            TyKind::Dyn(d, _) if *d == defs.unknown => Some(Dynamic::Unknown),
            TyKind::Dyn(d, _) if *d == defs.object => Some(Dynamic::Object),
            TyKind::Dyn(d, _) if *d == defs.function => Some(Dynamic::Function),
            _ => None,
        }
    }

    /// Is `t` a type whose values are no primitives (TypeScript's `object`): class and
    /// struct instances, object types, arrays, tuples, maps, functions, interface values and
    /// the dynamic types other than `unknown`? A union is one when each member is; enums,
    /// brands, literal types and `T | null` are not. A type parameter is one only through its
    /// bound (`Ctx::satisfies`).
    pub(crate) fn is_object_ty(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Array(_)
            | TyKind::Map(..)
            | TyKind::Tuple(_)
            | TyKind::Promise(..)
            | TyKind::Shared(_)
            | TyKind::Result(..)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_) => true,
            TyKind::Dyn(..) => self.dynamic(t) != Some(Dynamic::Unknown),
            // A deferred intersection, through its parts (`Ctx::holds_objects`).
            TyKind::Op(crate::hir::TyOp::Intersect, _) => self.holds_objects(t, &[]),
            TyKind::Adt(d, _) => {
                if let Some((_, members)) = self.union_def(t) {
                    return members.iter().all(|m| self.is_object_ty(*m));
                }
                self.enum_info(*d).is_none()
                    && self.brand_base(t).is_none_or(|b| self.is_object_ty(b))
            }
            _ => false,
        }
    }

    /// Is `t` a function type (what TypeScript's `Function` takes), or `Function` / `any`?
    pub(crate) fn is_function_ty(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            // A function with properties (#921).
            TyKind::Adt(..) => self.is_callable_object(t),
            TyKind::Dyn(..) => matches!(
                self.dynamic(t),
                Some(Dynamic::Function) | Some(Dynamic::Any)
            ),
            _ => false,
        }
    }

    /// Does the dynamic interface `iface` take values of type `t`? Every type is an `any` and
    /// an `unknown`; `object` takes non-primitive types and `Function` function types.
    /// `None` when `iface` is no dynamic interface.
    pub(crate) fn dynamic_takes(&self, iface: DefId, t: TyId) -> Option<bool> {
        let defs = self.any?;
        if iface == defs.any || iface == defs.unknown {
            Some(true)
        } else if iface == defs.object {
            Some(self.is_object_ty(t))
        } else if iface == defs.function {
            Some(self.is_function_ty(t))
        } else {
            None
        }
    }

    /// Is `t` `any` or `unknown`, or one of them or `null` (`any | null`)?
    pub(crate) fn maybe_dynamic(&self, t: TyId) -> bool {
        let t = self.ty.core(t).unwrap_or(t);
        self.dynamic(t).is_some()
    }

    /// The dynamic `undefined` as an `exp` (`any` / `unknown`): what a left-out `q?: any`
    /// field holds.
    pub(crate) fn dynamic_undefined(
        &mut self,
        exp: TyId,
        span: velt_common::Span,
    ) -> Option<crate::hir::Expr> {
        use crate::hir::{Expr, ExprKind, Lit};
        let impl_index = self.any_impl()?;
        let ty = self.dynamic_nothing_ty(Nothing::Undefined);
        let null = Expr {
            kind: ExprKind::Lit(Lit::Null),
            ty,
            span,
        };
        let kind = ExprKind::ToDyn {
            expr: Box::new(null),
            impl_index,
        };
        Some(Expr {
            kind,
            ty: exp,
            span,
        })
    }

    /// The type of the value a dynamic `null` (`Nothing::Null`) or `undefined` holds:
    /// `boolean | null` / `boolean | undefined`, whose nothing it is.
    pub(crate) fn dynamic_nothing_ty(&mut self, n: Nothing) -> TyId {
        let b = self.ty.bool_;
        let n = if n.has_null() {
            Nothing::Null
        } else {
            Nothing::Undefined
        };
        self.ty.intern(TyKind::Option(b, n))
    }
}

/// Is std method `def` `private`? In the app's stage of a check by units, told by std's unit's
/// summary (`units::Summaries::private_fns`) without reading the method's record.
fn private_std_method(cx: &Ctx, def: DefId) -> bool {
    match cx.units_stage == crate::units::Stage::App && def.0 < cx.unit_base {
        true => cx.unit_sums.private_fns.binary_search(&def).is_ok(),
        false => cx.fn_info(def).is_private,
    }
}

/// `Program::dyn_members`: every struct / class / object type's methods and accessors by name
/// (own ones first, then each base class's that are not overridden), then its `readonly`
/// fields, when a member of an `any` is read, called or written; `None` otherwise.
pub(crate) fn dyn_members(cx: &mut Ctx) -> Option<FxHashMap<DefId, Vec<DynMember>>> {
    if !cx.any.is_some_and(|a| a.members) && !accessor_literals_dynamic(cx) {
        return None;
    }
    // The tables are lowering's: a check nothing lowers needs none (by units std's stage reads
    // members of `any`, whatever the program does).
    if cx.lazy.check_only {
        return None;
    }
    let mut out = FxHashMap::default();
    // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's unit holds
    // every module, and reading a definition decodes it; the walk that finds those ran when the
    // program's build began, `lazy_std::units_unreached_hooks`).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        let Some(a) = cx.adt(d) else { continue };
        let generics = a.generics.names.len() as u32;
        let args: Vec<TyId> = (0..generics)
            .map(|k| cx.ty.intern(TyKind::Param(k)))
            .collect();
        let mut members: Vec<DynMember> = vec![];
        // The instance's fields (its bases' too): a field is an own property, so an accessor or
        // a method of the same name in the class chain (a base's `get x()` under a subclass's
        // `x = 5`, the one made for a field that implements an abstract member,
        // `collect/abstract_fields.rs`) is never reached through `any`, as in Node. An object
        // literal's method using `this` is both: the field holds it, the method says how.
        let fields: Vec<String> = cx.adt(d).map_or(vec![], |a| {
            a.fields.iter().map(|f| f.name.clone()).collect()
        });
        let (mut cur, mut cur_args) = (d, args);
        let mut levels = vec![];
        for _ in 0..64 {
            let Some(a) = cx.adt(cur) else { break };
            // A standard-library class's `private` members are not in its `any` table: no
            // program can name them (Node's `RegExp` has no `matchAt`), and their glue would only
            // cost code, and make the types it converts arguments to view types (#1831). A
            // program's own `private` members stay, as in Node.
            let std = cx.scopes[a.module].is_std;
            let mut own: Vec<(String, DefId)> = a
                .methods
                .iter()
                .filter(|(k, m)| !m.is_static && !is_private_key(k))
                .filter(|(_, m)| !(std && private_std_method(cx, m.def)))
                // `Error`'s `message` accessor and its overrides (`crate::error_message`): no
                // program can name the key, and `message` through `any` calls the hook.
                .filter(|(k, _)| k.as_str() != crate::error_message::KEY)
                .filter(|(_, m)| !crate::names_cause::unwritable(cx, m.def))
                .map(|(k, m)| (k.clone(), m.def))
                .collect();
            own.sort();
            let base = a.base;
            let owner = cx.ty.intern(TyKind::Adt(cur, cur_args.clone()));
            for (key, def) in own {
                // Before the others: an unsafe accessor is no accessor to a dynamic access.
                let unsafe_member = crate::body::unsafe_fn(cx, def);
                let kind = if unsafe_member && is_setter_key(&key) {
                    DynMemberKind::UnsafeSetter
                } else if unsafe_member {
                    DynMemberKind::Unsafe
                } else if is_setter_key(&key) {
                    DynMemberKind::Setter
                } else if cx.fn_info(def).is_getter {
                    DynMemberKind::Getter
                } else {
                    DynMemberKind::Method
                };
                let name = key_member_name(&key).to_string();
                if members
                    .iter()
                    .any(|m| m.name == name && m.kind.is_setter() == kind.is_setter())
                {
                    continue;
                }
                let accessor = is_setter_key(&key) || cx.fn_info(def).is_getter;
                let own = accessor || !cx.literal_structs.contains(&d);
                if own && fields.contains(&name) {
                    continue;
                }
                // A call through `any` gives the method's result, the receiver for one that
                // hands it back (`crate::hand_back`): a method of that name the program calls
                // through `any` gets a method returning it. A default its callers fill in is
                // filled in by the entry (#4069), also for the methods a conversion calls by
                // name (`valueOf`, `toJSON`).
                let called = cx.method_facts.call_names.contains(&name);
                let rest = kind == DynMemberKind::Method && cx.fn_info(def).rest;
                let def = match kind {
                    DynMemberKind::Method => crate::any_defaults::default_entry(cx, def, called),
                    _ => def,
                };
                members.push(DynMember {
                    name,
                    kind,
                    def,
                    owner,
                    rest,
                });
            }
            levels.push((cur, owner));
            let Some(base) = base else { break };
            let base = cx.subst(base, &cur_args);
            let Some(next) = cx.class_of(base) else { break };
            (cur, cur_args) = next;
        }
        for level in levels.into_iter().rev() {
            default_methods(cx, level, &fields, &mut members);
        }
        if cx.literal_structs.contains(&d) {
            literal_accessors(cx, d, &mut members);
        }
        let readonly: Vec<String> = cx
            .adt(d)
            .map(|a| {
                a.fields
                    .iter()
                    .filter(|f| f.readonly)
                    .map(|f| f.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let own_args = args_of(cx, d);
        let own = cx.ty.intern(TyKind::Adt(d, own_args));
        for name in readonly {
            members.push(DynMember {
                name,
                kind: DynMemberKind::ReadonlyField,
                def: d,
                owner: own,
                rest: false,
            });
        }
        if !members.is_empty() {
            out.insert(d, members);
        }
    }
    Some(out)
}

/// Adds to `members` the default methods class `d` (its type `owner`, where its members are) takes
/// over from interfaces: after the methods of all its base classes, those of the class nearest to the
/// root first, as `collect::lookup_method` finds them.
fn default_methods(
    cx: &mut Ctx,
    (d, owner): (DefId, TyId),
    fields: &[String],
    members: &mut Vec<DynMember>,
) {
    for m in iface_methods::inherited(cx, d) {
        if fields.contains(&m.name) || members.iter().any(|o| o.name == m.name) {
            continue;
        }
        let kind = match cx.fn_info(m.def).is_getter {
            true => DynMemberKind::Getter,
            false => DynMemberKind::Method,
        };
        let rest = cx.fn_info(m.def).rest;
        if let Some(def) = iface_methods::entry(cx, d, &m) {
            members.push(DynMember {
                name: m.name,
                kind,
                def,
                owner,
                rest,
            });
        }
    }
}

/// Does the program make object literals with accessors in its own modules (the standard
/// library's are not printed or serialized)? Then printing, `JSON.stringify` and `Object.keys` of
/// one, in an `any` or not (also inside another object), need its accessors listed, even where no
/// member is read through `any`, and whether or not the program has an `any` at all.
pub(crate) fn accessor_literals_dynamic(cx: &Ctx) -> bool {
    cx.literal_structs.iter().any(|&d| {
        cx.adt(d).is_some_and(|a| {
            !cx.scopes[a.module].is_std
                && (a.implements.iter()).any(|b| {
                    cx.iface(b.iface).is_some_and(|i| {
                        (i.methods.iter()).any(|m| m.is_getter || m.name.starts_with("set "))
                            || !field_getters(cx, d, i).is_empty()
                    })
                })
        })
    })
}

/// The name's end of the slot method of an interface field that an object literal fills with
/// `get f() { … }` (`body::expr::iface_object`), which tells such a getter from a function value
/// stored in the field.
pub(crate) const FIELD_GETTER: &str = "literal.<get>";

/// The fields of interface `i` that the object literal of struct `d` fills with a getter
/// `get f() { … }`, written as one (not a function value stored in the field): the index of
/// each, whose getter slot follows the methods' slots, and the slot.
fn field_getters(cx: &Ctx, d: DefId, i: &crate::defs::IfaceInfo) -> Vec<(usize, String, DefId)> {
    let is_struct = |t: TyId| matches!(cx.ty.kind(t), TyKind::Adt(s, _) if *s == d);
    let Some(imp) = cx.impls.iter().find(|m| is_struct(m.ty)) else {
        return vec![];
    };
    let n_methods = i.methods.len();
    let getter = FIELD_GETTER;
    (i.fields.iter().enumerate())
        .filter_map(|(k, f)| {
            let def = *imp.methods.get(n_methods + k)?;
            cx.fn_info(def)
                .name
                .ends_with(getter)
                .then(|| (k, f.name.clone(), def))
        })
        .collect()
}

/// The getters and setters of an object literal that implements an interface
/// (`body::expr::iface_object`), whose struct `d` holds them as functions in its fields: the
/// implementation's slots for them, so a read or write through `any` (or a view of the
/// literal, #1510) runs the accessor rather than reaching the function in the field (#1538).
fn literal_accessors(cx: &mut Ctx, d: DefId, members: &mut Vec<DynMember>) {
    let own = args_of(cx, d);
    let owner = cx.ty.intern(TyKind::Adt(d, own));
    let found = cx.impls.iter().position(|i| i.ty == owner);
    let Some(index) = found else {
        return;
    };
    let (iface, defs) = (cx.impls[index].iface, cx.impls[index].methods.clone());
    let Some(i) = cx.iface(iface) else {
        return;
    };
    let slots: Vec<(String, bool, TyId, usize)> = (i.methods.iter())
        .map(|m| (m.name.clone(), m.is_getter, m.ret, m.params.len()))
        .collect();
    // An interface field filled by `get f() { … }`: its getter slot runs the function, and
    // the setter slot of a `set f(v)` next to it runs that one (Node prints the field
    // `[Getter/Setter]`).
    for (k, name, def) in field_getters(cx, d, i) {
        if members.iter().any(|m| m.name == name) {
            continue;
        }
        let setter = cx.literal_field_setter(index as u32, k);
        members.push(DynMember {
            name: name.clone(),
            kind: DynMemberKind::Getter,
            def,
            owner,
            rest: false,
        });
        if let Some(def) = setter {
            members.push(DynMember {
                name,
                kind: DynMemberKind::Setter,
                def,
                owner,
                rest: false,
            });
        }
    }
    // The struct's fields: a getter written `get k() { … }` is a function in field `k` (a
    // value `k: v` filling a getter slot stays a field), a setter one in field `set k`.
    let fields: Vec<(String, TyId)> = (cx.adt(d).into_iter())
        .flat_map(|a| a.fields.iter().map(|f| (f.name.clone(), f.ty)))
        .collect();
    let has_field = |n: &str| fields.iter().any(|(f, _)| f == n);
    // A method using `this` is a function in field `m` that takes the object first
    // (`body::expr::literal_this`): the slot passes it, where a call of the field would not.
    let own_args = args_of(cx, d);
    let this_ty = cx.ty.intern(TyKind::Dyn(iface, own_args));
    let takes_this = |t: TyId, n: usize| match cx.ty.kind(t) {
        TyKind::FnPtr { params, .. } => params.len() == n + 1 && params[0] == this_ty,
        _ => false,
    };
    for ((name, getter, ret, n_params), def) in slots.into_iter().zip(defs) {
        let held = fields.iter().find(|(f, _)| *f == name).map(|(_, t)| *t);
        let (kind, name) = match name.strip_prefix("set ") {
            Some(n) if has_field(&name) => (DynMemberKind::Setter, n.to_string()),
            None if !getter && held.is_some_and(|t| takes_this(t, n_params)) => {
                (DynMemberKind::Method, name)
            }
            None if getter => {
                let is_fn = |t: TyId| matches!(cx.ty.kind(t), TyKind::FnPtr { .. });
                match held {
                    Some(t) if is_fn(t) && t != ret => (DynMemberKind::Getter, name),
                    _ => continue,
                }
            }
            _ => continue,
        };
        let setter = kind == DynMemberKind::Setter;
        let rest = kind == DynMemberKind::Method
            && held.is_some_and(|t| matches!(cx.ty.kind(t), TyKind::FnPtr { rest: true, .. }));
        if members
            .iter()
            .any(|m| m.name == name && (m.kind == DynMemberKind::Setter) == setter)
        {
            continue;
        }
        members.push(DynMember {
            name,
            kind,
            def,
            owner,
            rest,
        });
    }
}

/// The type parameters of `d` as types (`Param(0)`, ...).
fn args_of(cx: &mut Ctx, d: DefId) -> Vec<TyId> {
    let n = cx.adt(d).map_or(0, |a| a.generics.names.len()) as u32;
    (0..n).map(|k| cx.ty.intern(TyKind::Param(k))).collect()
}

impl Ctx<'_> {
    /// A member of an `any` is read or called: lowering adds the member slots
    /// (`Program::dyn_members`). `by`: the function whose body does; std's unit notes it, for
    /// the app's stage (`Summaries::member_readers`).
    pub(crate) fn note_dyn_members(&mut self, by: Option<DefId>) {
        self.fills_early.members_noted = true;
        self.give_dyn_members();
        // std's bodies in one context too, before std's end is marked (`Ctx::both_std_end`).
        let std_bodies = match self.units_stage {
            crate::units::Stage::Std => true,
            crate::units::Stage::Both => self.units && self.both_std_end == 0,
            crate::units::Stage::App => self.makes_unit(),
        };
        if std_bodies {
            self.unit_sums.member_readers.note(by);
        }
    }

    /// The program's `any` tables have the member slots.
    pub(crate) fn give_dyn_members(&mut self) {
        if let Some(a) = &mut self.any {
            a.members = true;
        }
    }

    /// [`Self::note_dyn_members`] of code of `module` in the body `by`, unless the module's doesn't
    /// count (`FnCx::note_dyn_members`).
    pub(crate) fn note_dyn_members_in(&mut self, module: usize, by: Option<DefId>) {
        let m = &self.modules[module];
        if m.path == crate::body::lazy_std::OWN_JSON_MODULE {
            return;
        }
        let by_name = crate::body::lazy_std::called_by_name(&m.path) && !m.path.ends_with(".test");
        self.fills_early.members_asked |= !m.is_std;
        if m.is_std && by_name {
            return;
        }
        // A std function is checked before the first call of it, also a call in code that is left out
        // (`std_guard`): it counts once it is live.
        if !self.reads_members_later(by) {
            self.note_dyn_members(by);
        }
    }

    /// User code holds a class instance with a text method in an `any` (`held`), or calls
    /// `concat` on a string or an `any` (`!held`): both together make the member slots.
    pub(crate) fn note_text_use(&mut self, held: bool) {
        if let Some(a) = &mut self.any {
            match held {
                true => a.held_text = true,
                false => a.concat = true,
            }
            a.members |= a.held_text && a.concat;
            self.fills_early.members_noted |= a.held_text && a.concat;
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    AnyDefs {
        any, unknown, object, function, imp, members, held_text, concat,
    }
}
