//! TypeScript's type operators on values and keys (https://veltlang.com/docs/reference/types/ "Type queries and
//! `keyof`"):
//!
//! - `typeof x` in a type: the type of a local, module constant or function, and `typeof a.b`
//!   the type of a field of one. A function's type includes its inferred result, so `typeof f`
//!   in a free function's signature waits until collection is finished (`Ctx::sig_fill`).
//! - `keyof T` on an object type: the union of its keys as string literal types.
//! - `ReturnType<F>` and `Parameters<F>` on a function type.
//!
//! `typeof f` of a generic or overloaded function is its generic function type or its set of
//! signatures (`crate::typeof_generic`). Anything Velt cannot represent exactly (a class's
//! constructor type, `keyof` of a class) is an error saying it is not supported yet, never an
//! approximation.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::defs::{DefInfo, FnSource, RetSource};
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::resolve::TyEnv;

#[path = "default_queries.rs"]
mod defaults;

/// Free functions' signatures with a type query that needs a body checked (`ReturnType<typeof
/// f>` of a function whose result is inferred) wait until collection is finished
/// (`Ctx::bodies_ok`, `collect::sigs::fill_deferred`).
#[derive(Clone, Default)]
pub(crate) struct SigQueries<'m> {
    /// A free function's signature is being resolved: a type query that needs a body defers it.
    pub sig_fill: bool,
    /// Set when the signature being resolved was deferred (`sig_fill`).
    pub sig_deferred: bool,
    /// The deferred signatures; a type query fills one on demand (`collect::sigs::fill_pending`).
    pub deferred_sigs: std::collections::BTreeMap<DefId, (&'m ast::FnSig, usize)>,
    /// Those being filled now, each with the name of the parameter (or function) whose type is
    /// being resolved: a query reaching one of them is a cycle (TS2502).
    pub filling_sigs: Vec<(DefId, String)>,
    /// The name spans of the parameters declared with a read-only array type (`xs: readonly
    /// string[]`): an argument for one may be a copy (`widen_fresh::readonly_array_arg`).
    pub readonly_params: rustc_hash::FxHashSet<velt_common::Span>,
    /// The name spans of the parameters with a default of their own (`key = f`, not `key?`,
    /// `key = null` or a rest parameter): the
    /// function may make values of a type parameter that only its default names
    /// (`FnCx::default_slots`).
    pub defaulted_params: rustc_hash::FxHashSet<velt_common::Span>,
    /// Resolving the argument of `ReturnType` or `Parameters`: as in TypeScript, `typeof f` of a
    /// generic `f` is its signature with each type parameter at its constraint, else `unknown`.
    pub erase_generics: bool,
    /// Resolving the type of a field (`Ctx::resolve_field_type`), and whether its type is a form
    /// Velt cannot give a field.
    pub in_field: bool,
    pub field_erased: bool,
    /// The spans of the constructor parameters being resolved that are parameter properties
    /// (`constructor(public owner: weak Node | null)`): their field reads the written type, so
    /// the parameter takes it without `weak` (`crate::weak_types::without_weak`).
    pub param_props: Vec<velt_common::Span>,
}

impl Ctx<'_> {
    /// `typeof x` / `typeof ns.f` / `typeof x.field`.
    pub(crate) fn resolve_query(
        &mut self,
        t: &ast::TypeExpr,
        path: &[ast::Ident],
        env: &TyEnv,
    ) -> TyId {
        // An empty path stands for a query the parser already reported.
        let Some(head) = path.first() else {
            return self.ty.error;
        };
        if head.name == "this" {
            self.err("`typeof this` is not supported yet (#936)", t.span);
            return self.ty.error;
        }
        // Without the word `typeof` the parser wrote it, for a parameter's default (`n = LIMIT`,
        // `defaults`).
        let stated = head.span.lo == t.span.lo;
        let local = self
            .query_locals
            .iter()
            .rev()
            .find(|(n, _)| *n == head.name)
            .map(|&(_, ty)| ty);
        let (ty, rest) = match local {
            Some(ty) => (ty, &path[1..]),
            None => {
                // `typeof ns.sub.x`: how many names lead to the member.
                let mut ns = 0;
                while ns + 1 < path.len() {
                    let key = crate::namespaces::path_key(self, env.module, &path[..=ns]);
                    if !self.scopes[env.module].namespaces.contains_key(&key) {
                        break;
                    }
                    ns += 1;
                }
                let (item, rest) = match ns > 0 {
                    true => (
                        self.lookup_path_at(env.module, &path[..=ns], t.span),
                        &path[ns + 1..],
                    ),
                    false => (
                        self.lookup_item_at(env.module, &head.name, head.span),
                        &path[1..],
                    ),
                };
                self.rec_item(path[path.len() - rest.len() - 1].span, item);
                let named = path[..path.len() - rest.len()]
                    .iter()
                    .map(|i| i.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                let member = match (item, rest) {
                    (Some(Item::Def(d)), [m, ..]) => self.query_member(d, m, stated, t.span),
                    _ => None,
                };
                if let Some(ty) = member {
                    return self.query_rest(ty, &rest[1..], t.span);
                }
                let ty = match item {
                    Some(Item::Def(d)) => self.query_def(d, &named, t.span),
                    Some(Item::Alias(_)) => {
                        self.only_a_type(&named, t.span);
                        return self.ty.error;
                    }
                    None => {
                        self.err(format!("cannot find `{named}` in this scope"), t.span);
                        return self.ty.error;
                    }
                };
                let ty = match stated && rest.is_empty() {
                    true => self.default_of_item(item, ty),
                    false => ty,
                };
                (ty, rest)
            }
        };
        self.query_rest(ty, rest, t.span)
    }

    /// The type of the fields `rest` of a value of type `ty`, one after the other.
    fn query_rest(&mut self, mut ty: TyId, rest: &[ast::Ident], span: Span) -> TyId {
        for seg in rest {
            if ty == self.ty.error {
                return ty;
            }
            ty = self.query_field(ty, seg, span);
        }
        if let TyKind::Closure(_) = self.ty.kind(ty) {
            self.err(
                "`typeof` of a local function value is not supported yet (#936)",
                span,
            );
            return self.ty.error;
        }
        ty
    }

    fn only_a_type(&mut self, name: &str, span: Span) {
        self.err(
            format!("`{name}` is a type, not a value: `typeof` needs a value"),
            span,
        );
    }

    /// The type of the value item `d` (named `name`).
    pub(crate) fn query_def(&mut self, d: DefId, name: &str, span: Span) -> TyId {
        match &self.info[d.0 as usize] {
            DefInfo::Fn(_) => self.query_fn(d, name, span),
            DefInfo::Global(g) => {
                let (module, ann, init) = (g.module, g.src.ann, g.src.init);
                // `const K = Symbol("k")`: the `unique symbol` type only `K` has.
                if let Some(t) = self.unique_symbol_type(d) {
                    return t;
                }
                if let Some(ann) = ann {
                    return self.resolve_type(ann, &TyEnv::new(module, &[]));
                }
                // `const s = "a"` is the literal type `"a"`, as in TypeScript.
                if let Some(lit) = init.and_then(literal_init) {
                    // `const N = 4` is the literal type `4` of `number` in TypeScript; Velt's
                    // number literal types divide as integers and take no arithmetic yet
                    // (#462), so it is `number` until they do.
                    if let ast::Lit::Int { suffix: None, .. }
                    | ast::Lit::Float { suffix: None, .. } = lit.lit
                    {
                        return self.ty.f64;
                    }
                    return match self.lit_value_of(&lit, span) {
                        Some(v) => self.lit_type(v),
                        None => self.ty.error,
                    };
                }
                // `const K = Symbol("k")` / `Symbol.for("k")` is a symbol (TypeScript's
                // `unique symbol`), known without checking the initializer.
                if init.is_some_and(symbol_init) {
                    return self.ty.intern(TyKind::Symbol);
                }
                if !self.bodies_ok {
                    return self.query_needs_body(name, "constant", span);
                }
                crate::body::ensure_global(self, d);
                self.global(d).map_or(self.ty.error, |g| g.ty)
            }
            DefInfo::Enum(_) if self.declared_enum(d).is_some() => {
                self.enum_object_type(d).unwrap_or(self.ty.error)
            }
            DefInfo::Adt(_) | DefInfo::Enum(_) => {
                self.error(
                    Diagnostic::error(
                        format!("`typeof {name}` (the type of `{name}` itself, not of its values) is not supported yet (#936)"),
                        span,
                    )
                    .with_note(format!("the type of its instances is `{name}`")),
                );
                self.ty.error
            }
            DefInfo::Iface(_) => {
                self.only_a_type(name, span);
                self.ty.error
            }
        }
    }

    /// `typeof f` for function `f`: its function type, with the result its body gives.
    fn query_fn(&mut self, d: DefId, name: &str, span: Span) -> TyId {
        if self.bodies_ok {
            // `function a(x: ReturnType<typeof b>)` before `b`: fill `b`'s signature first,
            // unless it is the one being resolved (TS2502).
            if let Some(i) = self.sigq.filling_sigs.iter().position(|f| f.0 == d) {
                let whose = self.sigq.filling_sigs.last().map_or("", |f| f.1.as_str());
                let whose = if whose.is_empty() { name } else { whose };
                let cycle: Vec<String> = self.sigq.filling_sigs[i..]
                    .iter()
                    .map(|f| format!("`{}`", self.fn_info(f.0).name))
                    .collect();
                let note = match &cycle[..] {
                    [_] => format!("the signature of `{name}` needs its own type"),
                    [rest @ .., last] => format!(
                        "the signatures of {} and {last} need each other's types",
                        rest.join(", ")
                    ),
                    [] => unreachable!("ICE: an empty cycle of signatures"),
                };
                self.error(
                    Diagnostic::error(format!("`{whose}` is referenced in its own type"), span)
                        .with_note(note),
                );
                return self.ty.error;
            }
            crate::collect::sigs::fill_pending(self, d);
        }
        // A generic function's own generic type, or an overloaded one's set of signatures
        // (`crate::typeof_generic`); `ReturnType` and `Parameters` take the erased signature.
        if !self.sigq.erase_generics {
            if let Some(t) = self.generic_query_type(d, span) {
                return t;
            }
        }
        let f = self.fn_info(d);
        // Generic only over what its callbacks throw (`setTimeout<E>(task: () => Promise<void,
        // E>, ms)`): the function type with those errors left out, as TypeScript's
        // declarations of such functions have no type parameters.
        let n = f.generics.len();
        let errors_only = n > 0
            && f.params
                .iter()
                .all(|p| !self.mentions_beyond_errors(p.ty, 0));
        let errors_only = errors_only && !self.mentions_beyond_errors(f.ret, 0);
        let erased = n > 0 && !errors_only && self.sigq.erase_generics && self.any.is_some();
        if n > 0 && !errors_only && !erased {
            self.error(
                Diagnostic::error(
                    format!("`typeof {name}` of a generic function is not supported yet (#936)"),
                    span,
                )
                .with_note("Velt's function types have no type parameters"),
            );
            return self.ty.error;
        }
        if f.is_async || f.is_generator {
            let what = if f.is_generator {
                "a generator"
            } else {
                "an async"
            };
            self.err(
                format!("`typeof {name}` of {what} function is not supported yet (#936)"),
                span,
            );
            return self.ty.error;
        }
        let ast_params = match f.source.get() {
            Some(FnSource::Decl(decl)) => &decl.sig.params[..],
            Some(FnSource::Default(sig, _)) => &sig.params[..],
            // The declaration's own, which std's unit keeps (a stub of its module has no items).
            None => match f.extern_sig {
                Some(sig) => &sig.params[..],
                None => &crate::collect::sigs::extern_sig(self, d, f.module).params[..],
            },
        };
        let special = ast_params.iter().find_map(|p| match () {
            _ if p.rest => Some("a rest parameter"),
            _ if p.optional => Some("an optional parameter"),
            _ if p.default.is_some() => Some("a parameter with a default"),
            _ => None,
        });
        if let Some(what) = special {
            self.err(
                format!("`typeof {name}` of a function with {what} is not supported yet (#936)"),
                span,
            );
            return self.ty.error;
        }
        if !self.bodies_ok {
            // Outside a signature being resolved (an interface or class field), from the
            // declaration alone; a signature has its own order and cycle errors (`sig_fill`).
            let resolving = self.sigq.filling_sigs.iter().any(|f| f.0 == d);
            if !self.sigq.sig_fill && !resolving {
                self.sigq.filling_sigs.push((d, name.to_string()));
                let t = self.declared_fn_type(d);
                self.sigq.filling_sigs.pop();
                if let Some(t) = t {
                    return t;
                }
            }
            return self.query_needs_body(name, "function", span);
        }
        let f = self.fn_info(d);
        let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
        let ret = match f.ret_source {
            RetSource::Known => f.ret,
            _ => crate::body::returns::ret_of(self, d, span),
        };
        let never = self.ty.never;
        let targs = match erased {
            true => self.erased_type_args(d),
            false => vec![never; n],
        };
        let params = params.iter().map(|&p| self.subst(p, &targs)).collect();
        let ret = self.subst(ret, &targs);
        let throws = crate::body::returns::throws_now(self, d, &targs, span).unwrap_or(never);
        let rest = crate::body::defaults::has_rest(self, d);
        self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// The type arguments that erase generic function `d`'s type parameters: a constraint that
    /// is a type (and names no other parameter), else `unknown`.
    pub(crate) fn erased_type_args(&mut self, d: DefId) -> Vec<TyId> {
        let f = self.fn_info(d);
        let n = f.generics.len();
        let constraints = f.generics.constraints.clone();
        let unknown = self.any.map_or(self.ty.error, |a| {
            self.ty.intern(TyKind::Dyn(a.unknown, vec![]))
        });
        (0..n)
            .map(|i| match constraints.get(i).copied().flatten() {
                Some(c) => {
                    let mut named = vec![];
                    crate::types::collect_params(&self.ty, c, &mut named);
                    if named.is_empty() {
                        c
                    } else {
                        unknown
                    }
                }
                None => unknown,
            })
            .collect()
    }

    /// The type of function `d` from its declaration alone, before signatures are resolved
    /// (`typeof f` in an interface field): a function with a written result and plain
    /// parameters, not async or a generator, with no `throws` written (its function type allows
    /// no error, as one written out would), and generic only in the errors of its callbacks
    /// (`setTimeout`, #6796), which `ReturnType` and `Parameters` leave out. `None` for any
    /// other.
    fn declared_fn_type(&mut self, d: DefId) -> Option<TyId> {
        let f = self.fn_info(d);
        let (module, Some(FnSource::Decl(decl))) = (f.module, f.source.get()) else {
            return None;
        };
        let sig = &decl.sig;
        let plain = sig
            .params
            .iter()
            .all(|p| !p.rest && !p.optional && p.default.is_none());
        let generic = !sig.generics.is_empty();
        if generic && !self.sigq.erase_generics || sig.is_async || sig.is_generator || !plain {
            return None;
        }
        if sig.throws.is_some() || sig.this_param.is_some() {
            return None;
        }
        let ret = sig.ret.as_ref()?;
        let names: Vec<String> = (sig.generics.iter()).map(|g| g.name.name.clone()).collect();
        let env = TyEnv::new(module, &names);
        let params: Vec<TyId> = sig
            .params
            .iter()
            .map(|p| self.resolve_type(&p.ty, &env))
            .collect();
        let ret = self.resolve_type(ret, &env);
        if params.contains(&self.ty.error) || ret == self.ty.error {
            return None;
        }
        let mut types = params.iter().chain([&ret]);
        if generic && types.any(|&t| self.mentions_beyond_errors(t, 0)) {
            return None;
        }
        let throws = self.ty.never;
        let errors = vec![throws; names.len()];
        let params = params.iter().map(|&p| self.subst(p, &errors)).collect();
        let ret = self.subst(ret, &errors);
        Some(self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        }))
    }

    /// Does `t` mention a type parameter other than as an error type (a function type's
    /// `throws`, a promise's rejection type)?
    pub(crate) fn mentions_beyond_errors(&self, t: TyId, depth: u32) -> bool {
        if depth > 32 {
            return true;
        }
        let m = |x: TyId| self.mentions_beyond_errors(x, depth + 1);
        match self.ty.kind(t) {
            TyKind::Param(_) | TyKind::Op(..) => true,
            TyKind::FnPtr { params, ret, .. } => params.iter().any(|p| m(*p)) || m(*ret),
            TyKind::Promise(v, _) => m(*v),
            TyKind::Adt(_, a) | TyKind::Dyn(_, a) | TyKind::Tuple(a) => a.iter().any(|x| m(*x)),
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Ptr(x) => m(*x),
            TyKind::Map(a, b) | TyKind::Result(a, b) => m(*a) || m(*b),
            _ => false,
        }
    }

    /// A query whose answer needs a body checked, before collection is finished: a free
    /// function's signature waits for the end of collection (`Ctx::sig_fill`); anywhere else it is
    /// not supported yet.
    fn query_needs_body(&mut self, name: &str, what: &str, span: Span) -> TyId {
        if self.sigq.sig_fill {
            self.sigq.sig_deferred = true;
        } else if self.erase_field_form() {
            return self.ty.error;
        } else {
            self.error(
                Diagnostic::error(
                    format!("`typeof {name}` of a {what} is not supported in this position yet (#936)"),
                    span,
                )
                .with_note("it is supported in function bodies and in the signatures of functions, not in classes and interfaces (fields and methods)"),
            );
        }
        self.ty.error
    }

    /// In the type of a field, a form Velt cannot give a field makes the field an `any`
    /// (`Self::resolve_field_type`): `true`, and the form is not reported.
    pub(crate) fn erase_field_form(&mut self) -> bool {
        self.sigq.field_erased |= self.sigq.in_field && self.any.is_some();
        self.sigq.field_erased
    }

    /// The type a field's written type `t` gives it. A field's type is one layout for every
    /// instantiation, so `emit: EmitFn<TEvents>`, a generic function type over a conditional
    /// one, and `typeof f` of a generic function whose declaration doesn't give its type (no
    /// written result), have no type of their own here: such a field is an `any`, whose value is
    /// called and read as TypeScript's erased code does. Nothing of the program's behavior changes; what is
    /// lost is TypeScript's checking of the uses.
    pub(crate) fn resolve_field_type(&mut self, t: &ast::TypeExpr, env: &TyEnv) -> TyId {
        let outer = (self.sigq.in_field, self.sigq.field_erased);
        (self.sigq.in_field, self.sigq.field_erased) = (true, false);
        let ty = self.resolve_type(t, env);
        let erased = self.sigq.field_erased;
        (self.sigq.in_field, self.sigq.field_erased) = outer;
        match (erased, self.any) {
            (true, Some(a)) => self.ty.intern(TyKind::Dyn(a.any, vec![])),
            _ => ty,
        }
    }

    /// The type of field `seg` of a value of type `ty` (`typeof config.port`).
    fn query_field(&mut self, ty: TyId, seg: &ast::Ident, span: Span) -> TyId {
        let shown = self.display(ty);
        let fields = match self.ty.kind(ty).clone() {
            TyKind::Adt(d, _) if self.adt(d).is_some_and(|a| a.kind != AdtKind::Struct) => {
                self.object_fields("typeof", ty, None, span)
            }
            _ => None,
        };
        let Some(fields) = fields else {
            self.err(
                format!("`typeof` of a member of `{shown}` is not supported yet (#936)"),
                seg.span,
            );
            return self.ty.error;
        };
        match fields.into_iter().find(|f| f.name == seg.name) {
            Some(f) if f.optional && self.dynamic(f.ty).is_none() => self.ty.option(f.ty),
            Some(f) => f.ty,
            None => {
                if !crate::collect::exports::member_maybe_dropped(self, ty, &seg.name) {
                    self.err(
                        format!("no field `{}` on type `{shown}`", seg.name),
                        seg.span,
                    );
                }
                self.ty.error
            }
        }
    }

    /// `keyof T`: the union of an object type's keys (`"a" | "b"`), or the keys of a record
    /// with literal keys.
    pub(crate) fn resolve_keyof(
        &mut self,
        t: &ast::TypeExpr,
        inner: &ast::TypeExpr,
        env: &TyEnv,
    ) -> TyId {
        let ty = self.resolve_type(inner, env);
        let ty = self.subst(ty, &env.args);
        if ty == self.ty.error {
            return ty;
        }
        // `keyof any` is every key type, `string | number | symbol`, as in TypeScript.
        if self.dynamic(ty) == Some(crate::any::Dynamic::Any) {
            let (s, n, y) = (self.ty.str_, self.ty.f64, self.ty.intern(TyKind::Symbol));
            return self.union_of(&[s, n, y], false, t.span);
        }
        // `unknown` has no keys, as in TypeScript.
        if self.dynamic(ty) == Some(crate::any::Dynamic::Unknown) {
            return self.ty.never;
        }
        if self.has_type_params(ty) && matches!(self.ty.kind(ty), TyKind::Param(_) | TyKind::Op(..))
        {
            if !self.defer_param_form() {
                // The parameter as written (`keyof T`), not its internal name.
                let shown = match &inner.kind {
                    ast::TypeExprKind::Named { path, args }
                        if path.len() == 1 && args.is_empty() =>
                    {
                        path[0].name.clone()
                    }
                    _ => self.display(ty),
                };
                self.err(
                    format!("`keyof {shown}` on a type parameter is not supported yet (#350)"),
                    t.span,
                );
            }
            return self.ty.error;
        }
        let shown = self.display(ty);
        // A record viewed with named members (`Record<string, any> & { $set: … }`, sigx's
        // `Signal` of a record) has the record's keys, which the members' names are among.
        let ty = self.record_view(ty).map_or(ty, |(base, _)| base);
        // A union's keys are the keys every member has (TypeScript).
        if let Some(members) = self.union_members(ty) {
            let mut common: Option<Vec<TyId>> = None;
            for m in members {
                let Some(fs) = self.plain_fields(m).filter(|_| self.is_object_value(m)) else {
                    self.err(
                        format!("`keyof {shown}` is not supported yet (#5165): `keyof` works on object types"),
                        t.span,
                    );
                    return self.ty.error;
                };
                let TyKind::Adt(d, _) = *self.ty.kind(m) else {
                    return self.ty.error;
                };
                let mut names = vec![];
                for f in fs {
                    let Ok(k) = self.key_literal(d, &f.name, t.span) else {
                        return self.ty.error;
                    };
                    names.push(k);
                }
                common = Some(match common {
                    None => names,
                    Some(c) => c.into_iter().filter(|n| names.contains(n)).collect(),
                });
            }
            let keys: Vec<TyId> = common.unwrap_or_default();
            return match keys.len() {
                0 => self.ty.never,
                1 => keys[0],
                _ => self.union_of(&keys, false, t.span),
            };
        }
        match self.ty.kind(ty).clone() {
            TyKind::Adt(d, args) if Some(d) == self.prelude_adt("Record") => {
                if args[0] != self.ty.str_ {
                    return args[0];
                }
                // A string index signature takes number keys too (TypeScript).
                let (s, n) = (self.ty.str_, self.ty.f64);
                self.union_of(&[s, n], false, t.span)
            }
            TyKind::Adt(d, _)
                if self.adt(d).is_some_and(|a| a.kind == AdtKind::Anon)
                    || self.field_only_of.contains_key(&d) =>
            {
                let Some(fields) = self.object_fields("keyof", ty, None, t.span) else {
                    return self.ty.error;
                };
                let mut keys: Vec<TyId> = vec![];
                // A template-literal index signature has no literal type here (#934).
                for f in fields
                    .iter()
                    .filter(|f| ast::key_pattern(&f.name).is_none())
                {
                    let Ok(k) = self.key_literal(d, &f.name, t.span) else {
                        return self.ty.error;
                    };
                    keys.push(k);
                }
                match keys.len() {
                    0 => self.ty.never,
                    1 => keys[0],
                    _ => self.union_of(&keys, false, t.span),
                }
            }
            // A class's or struct's public members, inherited ones too.
            TyKind::Adt(d, _) if self.adt(d).is_some() => {
                let Some(fields) = self.object_fields("keyof", ty, None, t.span) else {
                    return self.ty.error;
                };
                let mut names: Vec<String> = fields.into_iter().map(|f| f.name).collect();
                names.extend(self.public_methods(d));
                self.member_keys(names, t.span)
            }
            // An interface with methods (`interface Ctx { url: string; status(c: number): void }`).
            TyKind::Dyn(d, args) if self.dynamic(ty).is_none() && self.iface(d).is_some() => {
                self.iface_keys(d, &args, t.span)
            }
            _ => {
                self.err(
                    format!("`keyof {shown}` is not supported yet (#5165): `keyof` works on object types"),
                    t.span,
                );
                self.ty.error
            }
        }
    }

    /// The names of the public methods and accessors of class or struct `d` and its base classes,
    /// as they are declared (its bases are resolved: `object_fields`).
    fn public_methods(&self, d: DefId) -> Vec<String> {
        let mut names = vec![];
        let mut seen = vec![];
        let mut class = Some(d);
        while let Some(a) = class
            .filter(|c| !seen.contains(c))
            .and_then(|c| self.adt(c))
        {
            seen.extend(class);
            let methods = a.decl.get().into_iter().flat_map(|d| &d.methods);
            names.extend(
                methods
                    .filter(|m| !m.is_static && !m.is_private && !m.is_protected)
                    .map(|m| m.decl.sig.name.name.clone()),
            );
            class = (a.base).and_then(|b| match self.ty.kind(b) {
                TyKind::Adt(d, _) => Some(*d),
                _ => None,
            });
        }
        names
    }

    /// `ReturnType<F>` / `Parameters<F>` on a function type `F`.
    pub(crate) fn resolve_fn_operator(
        &mut self,
        t: &ast::TypeExpr,
        name: &str,
        args: &[ast::TypeExpr],
        env: &TyEnv,
    ) -> TyId {
        let outer = std::mem::replace(&mut self.sigq.erase_generics, true);
        let tys: Vec<TyId> = args.iter().map(|a| self.resolve_type(a, env)).collect();
        self.sigq.erase_generics = outer;
        let [f] = tys[..] else {
            self.err(
                format!(
                    "type `{name}` takes 1 type argument(s) but {} were supplied",
                    tys.len()
                ),
                t.span,
            );
            return self.ty.error;
        };
        if f == self.ty.error {
            return f;
        }
        match self.ty.kind(f).clone() {
            TyKind::FnPtr {
                params, ret, rest, ..
            } => match name {
                "ReturnType" => ret,
                // A parameter already reported (a cycle): no tuple with an error inside.
                _ if params.contains(&self.ty.error) => self.ty.error,
                // `(...xs: T[]) => R`: the rest parameter's array is the parameter list.
                _ if rest && params.len() == 1 => params[0],
                _ if rest => {
                    self.err(
                        "variadic tuple types (`[a: A, ...rest: T[]]`, the `Parameters` of a function type with a rest parameter after others) are not supported yet",
                        t.span,
                    );
                    self.ty.error
                }
                _ => self.ty.intern(TyKind::Tuple(params)),
            },
            TyKind::Param(_) => {
                self.err(
                    format!("`{name}` of a type parameter is not supported yet (#209)"),
                    t.span,
                );
                self.ty.error
            }
            _ => {
                let shown = self.display(f);
                self.err(
                    format!("`{name}` needs a function type; found `{shown}`"),
                    t.span,
                );
                self.ty.error
            }
        }
    }
}

/// The literal a constant's initializer is (`"a"`, `4`, `-1`, `true`), as a literal type.
/// Is `e` a call of `Symbol(…)` or `Symbol.for(…)`?
pub(crate) fn symbol_init(e: &ast::Expr) -> bool {
    let ast::ExprKind::Call { callee, .. } = &e.kind else {
        return false;
    };
    match &callee.kind {
        ast::ExprKind::Ident(i) => crate::global_this::global_spelling(&i.name) == "Symbol",
        ast::ExprKind::Member { object, prop, .. } => {
            prop.name == "for"
                && matches!(&object.kind, ast::ExprKind::Ident(i) if crate::global_this::global_spelling(&i.name) == "Symbol")
        }
        _ => false,
    }
}

pub(crate) fn literal_init(e: &ast::Expr) -> Option<ast::SignedLit> {
    match &e.kind {
        ast::ExprKind::Lit(
            lit @ (ast::Lit::Str(_)
            | ast::Lit::Int { .. }
            | ast::Lit::Float { .. }
            | ast::Lit::Bool(_)),
        ) => Some(ast::SignedLit {
            lit: lit.clone(),
            negative: false,
        }),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => match &expr.kind {
            ast::ExprKind::Lit(lit @ (ast::Lit::Int { .. } | ast::Lit::Float { .. })) => {
                Some(ast::SignedLit {
                    lit: lit.clone(),
                    negative: true,
                })
            }
            _ => None,
        },
        ast::ExprKind::Paren(inner) => literal_init(inner),
        _ => None,
    }
}

impl Ctx<'_> {
    /// An anonymous object type or a field-only interface's (whose keys are its fields).
    fn is_object_value(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _)
            if self.adt(*d).is_some_and(|a| a.kind == AdtKind::Anon)
                || self.field_only_of.contains_key(d))
    }
}
