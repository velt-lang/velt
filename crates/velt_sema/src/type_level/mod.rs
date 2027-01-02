//! Type-level evaluation (issue #934): conditional types with `infer`, mapped types, template
//! literal types, and the built-in `NonNullable`, `Exclude`, `Extract`, `Uppercase`,
//! `Lowercase`, `Capitalize` and `Uncapitalize`, as TypeScript evaluates them.
//!
//! Velt evaluates them where they are written, with a generic alias's arguments known: an alias
//! body is resolved once per use (`Ctx::expand_alias`), with `TyEnv::args` holding the
//! arguments, and alias arguments that are known types are passed on as they are
//! (`Ctx::item_type`), so `type A<T> = B<T>` evaluates `B` at `A`'s arguments. Names a type
//! binds (a mapped type's key, `infer X`, the member a distributive conditional is at) are
//! `TyEnv::locals`.
//!
//! A form whose argument is still a type parameter is deferred: an alias as `TyOp::Alias`, a form
//! written in a generic definition or in a generic function type's signature as `TyOp::Inline`
//! (`inline`, `crate::generic_fns`), evaluated with the arguments known. Where neither applies it
//! is a "not supported yet" error, never a guess. Declaring such an alias is fine, as in
//! TypeScript.
//!
//! An optional field's `T[K]` is `F | undefined`, as TypeScript reads it, so
//! `undefined extends T[K]` finds the optional keys; an optional field of a mapped type's result
//! drops that `undefined` again, and so does `-?`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{LitValue, Nothing, TyId, TyKind, TyOp};
use crate::resolve::TyEnv;
use crate::types::collect_params;

mod builtins;
mod by_name;
pub(crate) mod inline;
pub(crate) mod instances;
pub(crate) mod kept;
pub(crate) mod key_kinds;
mod mapped;
mod mapped_keys;
mod members;
mod positional;
mod relate;
mod shown;
mod template;

use relate::Slots;
pub(crate) use template::js_number;

/// `infer X` while a pattern is matched is the placeholder `Param(INFER_BASE + i)`.
pub(super) const INFER_BASE: u32 = 1 << 20;
/// `any` in a pattern: a placeholder that matches anything and is assignable to anything.
pub(super) const WILDCARD: u32 = INFER_BASE - 1;
/// `unknown` in a pattern: matches anything, and is assignable only to `any` and `unknown`
/// (in a function type's parameter).
pub(crate) const UNKNOWN: u32 = INFER_BASE - 2;
/// The most members a template literal type may expand to (TypeScript stops at 100 000).
pub(super) const MAX_TEMPLATE_MEMBERS: usize = 10_000;

/// The aliases expanded within the outermost use of one ([`State::mentioned`]). Only there: what
/// a name means may change between two uses, as declarations are filled in.
#[derive(Clone, Default)]
pub(crate) struct Mentioned {
    /// By alias, type arguments, and whether an argument of an alias around it is still a type
    /// parameter or an async function's or a generator's result is being resolved
    /// (`State::deferring`, `FnSites`), which its own types depend on.
    pub(crate) types: rustc_hash::FxHashMap<(u32, Vec<TyId>, [bool; 3]), TyId>,
    /// How often an alias still being expanded was mentioned: what holds one isn't known yet.
    pub(crate) open: u32,
}

/// The state of type-level evaluation, kept in `Ctx`.
#[derive(Clone, Default)]
pub(crate) struct State {
    /// While an alias is expanded: the outermost use of an alias, as written, where a
    /// type-level form that can't be evaluated is reported.
    pub(crate) alias_site: Option<Span>,
    /// While an alias written with type arguments is expanded: that outermost use, where a
    /// `Ptr<T>` in its body (also through a conditional type) whose pointee they made one C
    /// has no values of is reported (`Ctx::ptr_type_written`, #3094).
    pub(crate) ptr_site: Option<Span>,
    /// The spans a refused pointee was reported at (`Ctx::refuse_pointee`): an alias's body is
    /// resolved at every use, and its mistake is reported once.
    pub(crate) ptr_refused: rustc_hash::FxHashSet<Span>,
    /// How many pointees were refused so far: an expansion that refused one isn't walked
    /// again for them (`Ctx::alias_written`).
    pub(crate) ptr_refusals: u32,
    /// The pointer types whose pointee was refused: they stay pointer types, and a C signature
    /// or struct that holds one isn't refused again for it (`c_sig::is_c_ptr`).
    pub(crate) ptr_refused_types: rustc_hash::FxHashSet<TyId>,
    /// A union made since this was cleared has lost a member: a union alias that is still being
    /// resolved (`crate::recursive_unions`) and has no members yet. A tuple type with an array
    /// rest made of one is refused (`crate::variadic_tuples`).
    pub(crate) open_union: bool,
    /// While a call's argument is checked against its parameter's type: the argument, where a
    /// deferred intersection that can't be reduced at these type arguments is reported.
    pub(crate) use_site: Option<Span>,
    /// While the expected type of an argument that is an array literal or an arrow is made: a
    /// tuple with a spread whose type parameter is still unknown keeps its shape (`[X, ...?]`)
    /// instead of becoming `Error`, so the literal is typed as a tuple (`crate::tuple_rest`).
    pub(crate) open_rest: bool,
    /// Why the last tuple matched against a tuple with a spread didn't match (a member of a
    /// union too short, or an element of another type): a note on the call's "cannot infer".
    pub(crate) tuple_rest_miss: Option<String>,
    /// How object types' properties whose names spell numbers were named (`key_kinds`).
    pub(crate) key_kinds: rustc_hash::FxHashMap<(crate::hir::DefId, String), key_kinds::KeyKind>,
    /// How many alias expansions in progress have an argument that is a type parameter: a form
    /// that needs that argument defers the alias (`TyKind::Op`) instead of failing.
    pub(crate) deferring: u32,
    /// A union keeps its enums beside their own type (`Kind | string`): a type parameter's bound
    /// (`collect::shapes::resolve_bounds`), a generic union at an enum (`Ctx::canon_union`).
    pub(crate) keeps_enums: bool,
    /// The alias being expanded needs an argument that is still a type parameter.
    pub(crate) stuck: bool,
    /// While a callable alias is expanded again (`Ctx::alias_body`): a parameter type of a
    /// function type in it that needs a type parameter is deferred on its own, as a form over
    /// the alias's parameters (`TyOp::Inline`), instead of the whole alias: the spans of those
    /// function types.
    pub(crate) callable_params: Vec<Span>,
    /// While an alias is expanded: what the aliases it mentions expanded to, so each is expanded
    /// once in it however often it is mentioned (`Ctx::expand_alias`, #5605).
    pub(crate) mentioned: Mentioned,
    /// Where each deferred type was first written (reductions report there).
    pub(crate) op_sites: rustc_hash::FxHashMap<TyId, Span>,
    /// The sites of the deferred intersections (`op_sites`) one reduction of which was
    /// reported: a reduction at an instantiation, with no use to report at, is not reported
    /// again.
    pub(crate) failed_sites: rustc_hash::FxHashSet<Span>,
    /// The module each deferred intersection was written in (its object type is made there).
    pub(crate) op_modules: rustc_hash::FxHashMap<TyId, usize>,
    /// The parts of each object type an intersection made (`A & { id: string }`), so inference
    /// through `T & { id: string }` binds `T` to `A`, as TypeScript does (`Ctx::match_ty`).
    pub(crate) intersection_parts: rustc_hash::FxHashMap<TyId, Vec<TyId>>,
    /// Each conversion's requirement (`TyOp::Convert`) by (from, to, where it is)
    /// (`crate::generic_spread`).
    pub(crate) converts: rustc_hash::FxHashMap<(TyId, TyId, Span), TyId>,
    /// How many requirements got a number of their own. (More than `converts` holds: an expression
    /// tried and then checked has two.)
    pub(crate) converts_made: u32,
    /// The conversions (`TyOp::Convert` numbers) of a spread built as its target type.
    pub(crate) spread_into: rustc_hash::FxHashSet<u32>,
    /// Each deferred type with concrete arguments, reduced (`hir::Program::type_ops`).
    pub(crate) reduced: rustc_hash::FxHashMap<TyId, TyId>,
    /// The errors each reduction in `reduced` reported (`Ctx::reduce_op`), to report again
    /// where a rollback dropped them.
    pub(crate) kept: kept::Kept,
    /// The deferred forms written outside aliases (`TyOp::Inline`).
    pub(crate) inline: inline::Forms,
    /// The alias each deferred alias is known by (`Ctx::canonical_alias`).
    pub(crate) alias_canon: rustc_hash::FxHashMap<u32, u32>,
    /// Per alias body that means the same in every module: the first alias with it.
    pub(crate) alias_shapes: rustc_hash::FxHashMap<(usize, String), u32>,
    /// The aliases expanded so far (`Ctx::alias_once`).
    pub(crate) expanded: Expanded,
}

/// What an alias is, and the sites it resolves through (`throws::site_twins`).
pub(crate) type ExpandedType = (TyId, Vec<velt_common::Span>);

/// What each alias is at its arguments, where that is the same wherever it is written
/// (`Ctx::alias_once`).
#[derive(Clone, Default)]
pub(crate) struct Expanded {
    /// By alias, whether its unions keep an enum beside its base (`keeps_enums`), and arguments.
    pub(crate) types: rustc_hash::FxHashMap<(u32, bool, Vec<TyId>), ExpandedType>,
    /// How many modules there were: a std module loaded since may declare a name one uses.
    pub(crate) modules: usize,
    /// How many recursive union aliases are being resolved: their unions have no members yet.
    pub(crate) recursions: u32,
    /// How often expansion met the alias itself or a method signature still being collected.
    pub(crate) unsettled: u32,
    /// An unwritten result encountered by the current question, if any.
    missing_result: Option<(String, Span)>,
    pub(crate) pending_methods: Vec<PendingMethod>,
}

/// A negative answer during collection that depends on a method body.
/// Save the instantiated types, not the environment that computed them.
/// The spelling distinguishes a method from a function-valued property.
#[derive(Clone)]
pub(crate) struct PendingMethod {
    subject: TyId,
    pattern: TyId,
    written: Box<ast::TypeExpr>,
    module: usize,
    slots: usize,
    name: String,
    site: Span,
}

impl PendingMethod {
    pub(crate) fn check(self, cx: &mut Ctx) {
        let mut slots = Slots::new(self.slots);
        slots.types_only = true;
        let at = members::Pattern::new(self.module, &self.written);
        if cx.relate_at(self.subject, self.pattern, &mut slots, at) {
            cx.err(format!("write the return type of `{}` explicitly because its inferred result changes this conditional type", self.name), self.site);
        }
    }
}

/// The deferred types lowering may meet, with what they reduce to (`hir::Program::type_ops`):
/// every reduction sema made, after readonly erasure. [`instances::reach`] has reduced each one
/// an instantiation of a generic definition reaches.
pub(crate) fn lowered_ops(cx: &mut Ctx) -> rustc_hash::FxHashMap<TyId, TyId> {
    std::mem::take(&mut cx.type_level.reduced)
}

/// What a conditional type tests: a type, or `null` / `undefined` (which are not types alone).
#[derive(Clone, Copy, Debug)]
pub(super) enum Subject {
    Ty(TyId),
    Nothing(Nothing),
}

/// What `infer X` found: a type, or nothing (TypeScript's `unknown`).
pub(super) type Binds = Vec<(String, Option<TyId>)>;

impl Ctx<'_> {
    /// Does `t` mention a type parameter (pattern placeholders aside)?
    pub(crate) fn has_type_params(&self, t: TyId) -> bool {
        let mut ps = vec![];
        collect_params(&self.ty, t, &mut ps);
        ps.iter().any(|p| *p < UNKNOWN)
    }

    /// `t`, resolved in `env`, with the alias's arguments substituted. `None` (reported, unless
    /// unused aliases are being checked) while it still mentions a type parameter.
    fn known_type(&mut self, t: TyId, env: &TyEnv, what: &str, span: Span) -> Option<TyId> {
        let t = self.subst(t, &env.args);
        if t == self.ty.error {
            return None;
        }
        if !self.has_type_params(t) {
            return Some(t);
        }
        if !self.defer_param_form() && !self.erase_field_form() {
            // At the use of the alias whose body has the form, where the type parameter is.
            let span = self.type_level.alias_site.unwrap_or(span);
            let msg = format!("{what} over a type parameter is not supported yet");
            self.error(
                Diagnostic::error(msg, span)
                .with_note("Velt evaluates conditional, mapped and template literal types where their type arguments are known; in generic code they would need deferred evaluation (#934)"),
            );
        }
        None
    }

    /// A form needs a type argument that is still a type parameter. Inside an alias expanded
    /// with such an argument, the alias is deferred (`true`: nothing to report); `true` also
    /// while unused aliases are checked on their own. `false`: report the form.
    pub(crate) fn defer_param_form(&mut self) -> bool {
        if self.type_level.deferring > 0 {
            self.type_level.stuck = true;
            return true;
        }
        self.checking_unused_aliases
    }

    /// The deferred application of alias `a` to `args` (which mention type parameters), as
    /// written at `span`.
    pub(crate) fn deferred_alias(&mut self, a: u32, args: Vec<TyId>, span: Span) -> TyId {
        let a = self.canonical_alias(a);
        let op = self.ty.intern(TyKind::Op(TyOp::Alias(a), args));
        self.type_level.op_sites.entry(op).or_insert(span);
        op
    }

    /// Deferred type `t`, whose arguments are now concrete, evaluated (memoized); `Error`, with
    /// no second report, when an argument is one. The errors of its reduction are kept with the
    /// memo: a use that finds it after a trial check dropped them (`recheck::Mark::rollback`, a
    /// closure group's rounds) reports them again, so a program that checks clean never holds
    /// an `Error` type that lowering would meet.
    pub(crate) fn reduce_op(&mut self, t: TyId) -> TyId {
        if let Some(&r) = self.type_level.reduced.get(&t) {
            self.report_reduction_again(t);
            return r;
        }
        let before = self.diags.len();
        let r = self.reduce_op_once(t);
        if self.type_level.reduced.contains_key(&t) {
            self.keep_reduction_errors(t, before);
        }
        r
    }

    /// [`reduce_op`](Self::reduce_op) of a deferred type not memoized yet.
    fn reduce_op_once(&mut self, t: TyId) -> TyId {
        let (o, args) = match self.ty.kind(t).clone() {
            TyKind::Op(o, args) if !matches!(o, TyOp::ErrSite(_)) => (o, args),
            _ => return t,
        };
        // (A `...rest` whose type is an error is reported where it stands: `Ctx::reduce_rest`.)
        let rest = matches!((o, &args[..]), (TyOp::Convert(_), &[from, _, _, _, _]) if !self.ty.has_error(from));
        if !rest && args.iter().any(|x| self.ty.has_error(*x)) {
            return self.ty.error;
        }
        if let TyOp::Inline(i) = o {
            let span = self
                .type_level
                .op_sites
                .get(&t)
                .copied()
                .unwrap_or(Span::DUMMY);
            let r = self.reduce_inline(i, args, span);
            return *self.type_level.reduced.entry(t).or_insert(r);
        }
        let TyOp::Alias(a) = o else {
            // At the argument whose expected type needs it, else where it was written.
            let span = self
                .type_level
                .alias_site
                .or(self.type_level.use_site)
                .or_else(|| self.type_level.op_sites.get(&t).copied())
                .unwrap_or(Span::DUMMY);
            let written = self.type_level.op_sites.get(&t).copied();
            // Reduced where it was written (at an instantiation), after a use of it with other
            // type arguments failed: reported once, at that use.
            let unplaced =
                self.type_level.alias_site.is_none() && self.type_level.use_site.is_none();
            let quiet =
                unplaced && written.is_some_and(|w| self.type_level.failed_sites.contains(&w));
            let before = self.diags.len();
            let r = self.reduce_part_op(o, t, args, span);
            if quiet {
                self.diags.truncate(before);
            } else if let Some(w) = written.filter(|_| self.diags.len() > before) {
                self.type_level.failed_sites.insert(w);
            }
            self.type_level.reduced.insert(t, r);
            return r;
        };
        let span = self
            .type_level
            .alias_site
            .or_else(|| self.type_level.op_sites.get(&t).copied())
            .unwrap_or(self.aliases[a as usize].decl.name.span);
        let r = match self.recursive_union(a, args.clone(), span) {
            Some(r) => r,
            None => self.alias_body(a, args, span),
        };
        self.type_level.reduced.insert(t, r);
        r
    }

    /// `C extends E ? T : F`.
    pub(crate) fn resolve_conditional(
        &mut self,
        t: &ast::TypeExpr,
        c: &ast::ConditionalType,
        env: &TyEnv,
    ) -> TyId {
        let naked = naked_param(&c.check, env);
        let subjects = match &c.check.kind {
            ast::TypeExprKind::Undefined => vec![Subject::Nothing(Nothing::Undefined)],
            ast::TypeExprKind::Null => vec![Subject::Nothing(Nothing::Null)],
            _ => {
                let ct = self.resolve_type(&c.check, env);
                let Some(ct) = self.known_type(ct, env, "a conditional type", c.check.span) else {
                    return self.ty.error;
                };
                match naked {
                    // A naked type parameter distributes over a union (`never` gives `never`).
                    Some(_) => self.subjects_of(ct),
                    None => vec![Subject::Ty(ct)],
                }
            }
        };
        let mut out = vec![];
        let mut nothing: Option<Nothing> = None;
        for s in subjects {
            if let Some(r) = self.conditional_over_any(s, c, naked, env, &mut out) {
                return r;
            }
            if matches!(s, Subject::Ty(st) if self.dynamic(st) == Some(crate::any::Dynamic::Any))
                && !is_name(&c.extends, "any")
                && !is_name(&c.extends, "unknown")
            {
                continue;
            }
            let Ok(found) = self.match_pattern(s, &c.extends, env) else {
                return self.ty.error;
            };
            let (branch, binds) = match found {
                Some(b) => (&c.then, b),
                None => (&c.else_, vec![]),
            };
            let mut inner = env.clone();
            bind_all(&mut inner, binds);
            match (s, naked) {
                (Subject::Ty(st), Some(name)) => inner.locals.push((name.to_string(), st)),
                (Subject::Nothing(n), Some(name)) => {
                    if is_name(branch, name) {
                        nothing = Some(nothing.map_or(n, |m| m.join(n)));
                        continue;
                    }
                    if mentions(branch, name) {
                        self.err(
                            format!("`{name}` at `{}` in a conditional type's branch is not supported yet (#934)", n.word()),
                            branch.span,
                        );
                        return self.ty.error;
                    }
                }
                (_, None) => {}
            }
            let r = self.resolve_type(branch, &inner);
            if r == self.ty.error {
                return r;
            }
            out.push(r);
        }
        self.rejoin_booleans(&mut out);
        match (out.as_slice(), nothing) {
            ([one], None) => *one,
            _ => self.union_with(&out, nothing, t.span),
        }
    }

    /// `any extends E ? T : F` (`s` is `any`, `E` isn't): `T | F`, each `infer` of `E` at
    /// `unknown`, as TypeScript has it. Adds them to `out`; `Some` with the result when one of
    /// them takes in all others (`any`, `unknown`) or is an error.
    fn conditional_over_any(
        &mut self,
        s: Subject,
        c: &ast::ConditionalType,
        naked: Option<&str>,
        env: &TyEnv,
        out: &mut Vec<TyId>,
    ) -> Option<TyId> {
        let Subject::Ty(st) = s else {
            return None;
        };
        if self.dynamic(st) != Some(crate::any::Dynamic::Any)
            || is_name(&c.extends, "any")
            || is_name(&c.extends, "unknown")
        {
            return None;
        }
        let mut with_any = env.clone();
        if let Some(name) = naked {
            with_any.locals.push((name.to_string(), st));
        }
        let mut then_env = with_any.clone();
        then_env.unknowns.extend(infer_names(&c.extends));
        for (branch, inner) in [(&c.then, &then_env), (&c.else_, &with_any)] {
            let r = self.resolve_type(branch, inner);
            if r == self.ty.error || self.dynamic(r).is_some() {
                return Some(r);
            }
            if r != self.ty.never && !out.contains(&r) {
                out.push(r);
            }
        }
        None
    }

    /// `true` and `false` both among `ts` are `boolean` again.
    fn rejoin_booleans(&mut self, ts: &mut Vec<TyId>) {
        let t = self.lit_type(LitValue::Bool(true));
        let f = self.lit_type(LitValue::Bool(false));
        if let (Some(i), true) = (
            ts.iter().position(|x| *x == t || *x == f),
            ts.contains(&t) && ts.contains(&f),
        ) {
            ts[i] = self.ty.bool_;
            ts.retain(|x| *x != t && *x != f);
        }
    }

    /// The members a distributive conditional type tests one by one (`boolean` is
    /// `true | false`).
    fn subjects_of(&mut self, t: TyId) -> Vec<Subject> {
        let mut out = vec![];
        let (core, nothing) = match *self.ty.kind(t) {
            TyKind::Option(p, n) => (p, Some(n)),
            _ => (t, None),
        };
        if core != self.ty.never {
            let ms = self.union_members(core).unwrap_or_else(|| vec![core]);
            for m in ms {
                if m == self.ty.bool_ {
                    for b in [true, false] {
                        out.push(Subject::Ty(self.lit_type(LitValue::Bool(b))));
                    }
                } else {
                    out.push(Subject::Ty(m));
                }
            }
        }
        match nothing {
            Some(Nothing::Both) => {
                out.push(Subject::Nothing(Nothing::Null));
                out.push(Subject::Nothing(Nothing::Undefined));
            }
            Some(n) => out.push(Subject::Nothing(n)),
            None => {}
        }
        out
    }

    /// Does `s` extend pattern `pat`? `Some` with what each `infer X` found; `Err` after an
    /// error.
    fn match_pattern(
        &mut self,
        s: Subject,
        pat: &ast::TypeExpr,
        env: &TyEnv,
    ) -> Result<Option<Binds>, ()> {
        match &pat.kind {
            ast::TypeExprKind::TemplateLiteral { quasis, types } => {
                return self.match_template(s, quasis, types, env);
            }
            ast::TypeExprKind::Undefined | ast::TypeExprKind::Null => {
                let want = match pat.kind {
                    ast::TypeExprKind::Null => Nothing::Null,
                    _ => Nothing::Undefined,
                };
                let ok = match s {
                    Subject::Nothing(n) => n == want,
                    Subject::Ty(t) => t == self.ty.never,
                };
                return Ok(ok.then(Vec::new));
            }
            _ => {}
        }
        let names = infer_names(pat);
        let mut inner = env.clone();
        for (i, n) in names.iter().enumerate() {
            let p = self.ty.param(INFER_BASE + i as u32);
            inner.locals.push((n.clone(), p));
        }
        for (n, w) in [("any", WILDCARD), ("unknown", UNKNOWN)] {
            if !env.params.iter().any(|p| p == n) {
                let w = self.ty.param(w);
                inner.locals.push((n.to_string(), w));
            }
        }
        let p = self.resolve_type(pat, &inner);
        if p == self.ty.error {
            return Err(());
        }
        let Some(p) = self.known_type(p, env, "a conditional type", pat.span) else {
            return Err(());
        };
        let mut slots = Slots::new(names.len());
        slots.types_only = true;
        let before = self.diags.len();
        // Resolving a signature can ask another conditional question.
        let outer = self.type_level.expanded.missing_result.take();
        let ok = match s {
            Subject::Ty(t) => {
                self.relate_at(t, p, &mut slots, members::Pattern::new(env.module, pat))
            }
            Subject::Nothing(n) => self.relate_nothing(n, p),
        };
        let missing = std::mem::replace(&mut self.type_level.expanded.missing_result, outer);
        // A signature that could not be collected isn't a negative
        // answer. Don't use the false arm and report spurious mismatches.
        if self.diags.len() != before {
            return Err(());
        }
        if !ok {
            if let (Subject::Ty(subject), Some((name, site))) = (s, missing) {
                self.type_level
                    .expanded
                    .pending_methods
                    .push(PendingMethod {
                        subject,
                        pattern: p,
                        written: Box::new(pat.clone()),
                        module: env.module,
                        slots: names.len(),
                        name,
                        site,
                    });
            }
            return Ok(None);
        }
        let found = self.finish_slots(slots, env.module, pat.span)?;
        Ok(Some(names.into_iter().zip(found).collect()))
    }

    /// `t` without `undefined` (`T | undefined` → `T`).
    pub(crate) fn without_undefined(&mut self, t: TyId) -> TyId {
        match *self.ty.kind(t) {
            TyKind::Option(p, Nothing::Undefined) => p,
            TyKind::Option(p, Nothing::Both) => self.ty.option_of(p, Nothing::Null),
            _ => t,
        }
    }
}

/// `s` as an array index (a canonical integer below 2^32 - 1), the keys JavaScript orders first.
fn array_index(s: &str) -> Option<u32> {
    let i: u32 = s.parse().ok()?;
    (i < u32::MAX && i.to_string() == s).then_some(i)
}

/// The name of `t` when it is a naked type parameter (an alias's parameter, or a name a mapped
/// type or `infer` binds): a conditional type over it distributes over unions.
fn naked_param<'a>(t: &'a ast::TypeExpr, env: &TyEnv) -> Option<&'a str> {
    match &t.kind {
        ast::TypeExprKind::Named { path, args } if path.len() == 1 && args.is_empty() => {
            let n = path[0].name.as_str();
            (env.locals.iter().any(|(l, _)| l == n) || env.params.iter().any(|p| p == n))
                .then_some(n)
        }
        _ => None,
    }
}

/// Is `t` an `infer` name that found nothing (TypeScript's `unknown`)?
fn unknown_name(t: &ast::TypeExpr, env: &TyEnv) -> bool {
    match &t.kind {
        ast::TypeExprKind::Named { path, args } if path.len() == 1 && args.is_empty() => {
            env.unknowns.iter().any(|u| *u == path[0].name)
                && !env.locals.iter().any(|(l, _)| *l == path[0].name)
        }
        _ => false,
    }
}

/// Is `t` exactly the type named `name`?
fn is_name(t: &ast::TypeExpr, name: &str) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if path.len() == 1 && args.is_empty() && path[0].name == name)
}

/// Does `t` mention the type named `name` anywhere?
fn mentions(t: &ast::TypeExpr, name: &str) -> bool {
    struct Finder<'n> {
        name: &'n str,
        found: bool,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Finder<'_> {
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            self.found |= matches!(&t.kind, ast::TypeExprKind::Named { path, .. }
                if path.len() == 1 && path[0].name == self.name);
        }
    }
    let mut f = Finder { name, found: false };
    velt_syntax::visit::walk_type_expr(t, &mut f);
    f.found
}

/// The names `infer X` binds in pattern `t`, in source order (not inside a nested conditional
/// type, whose own `infer`s are its own).
fn infer_names(t: &ast::TypeExpr) -> Vec<String> {
    fn go(t: &ast::TypeExpr, out: &mut Vec<String>) {
        use ast::TypeExprKind as K;
        match &t.kind {
            K::Infer(n) => {
                if !out.contains(&n.name) {
                    out.push(n.name.clone());
                }
            }
            K::Conditional(_) => {}
            K::Named { args, .. } => args.iter().for_each(|a| go(a, out)),
            K::Array(e)
            | K::KeyOf(e)
            | K::Weak(e)
            | K::Construct { ty: e, .. }
            | K::TupleRest(e)
            | K::TupleOptional(e) => go(e, out),
            K::Tuple { elems: ts, .. } | K::Union(ts) | K::Intersection(ts) => {
                ts.iter().for_each(|a| go(a, out))
            }
            K::Indexed { object, key } => {
                go(object, out);
                go(key, out);
            }
            K::Function {
                params,
                ret,
                throws,
                ..
            } => {
                params.iter().for_each(|a| go(a, out));
                go(ret, out);
                if let Some(e) = throws {
                    go(e, out);
                }
            }
            K::GenericFunction { ty, .. } => go(ty, out),
            K::Object(fs) => fs.iter().for_each(|f| go(&f.ty, out)),
            K::IndexSig { fields, value, .. } => {
                fields.iter().for_each(|f| go(&f.ty, out));
                go(value, out);
            }
            K::Mapped(m) => go(&m.value, out),
            K::Callable { sigs, members } => {
                go(&crate::call_sigs::lower(sigs, members, t.span), out)
            }
            K::TemplateLiteral { types, .. } => types.iter().for_each(|a| go(a, out)),
            K::Predicate { .. }
            | K::Literal(_)
            | K::Null
            | K::Undefined
            | K::Void
            | K::Query(_) => {}
        }
    }
    let mut out = vec![];
    go(t, &mut out);
    out
}

/// [`infer_names`], for scoping names.
pub(super) fn infer_names_ref(t: &ast::TypeExpr) -> Vec<&str> {
    fn go<'t>(t: &'t ast::TypeExpr, out: &mut Vec<&'t str>) {
        use velt_syntax::visit::{walk_type_expr, Visit};
        struct F<'o, 't>(&'o mut Vec<&'t str>);
        impl<'t> Visit<'t> for F<'_, 't> {
            fn ty(&mut self, t: &'t ast::TypeExpr) {
                if let ast::TypeExprKind::Infer(n) = &t.kind {
                    self.0.push(&n.name);
                }
            }
        }
        walk_type_expr(t, &mut F(out));
    }
    let mut out = vec![];
    go(t, &mut out);
    out
}

/// Records what `infer` found in `env`.
fn bind_all(env: &mut TyEnv, binds: Binds) {
    for (n, b) in binds {
        match b {
            Some(t) => env.locals.push((n, t)),
            None => env.unknowns.push(n),
        }
    }
}
