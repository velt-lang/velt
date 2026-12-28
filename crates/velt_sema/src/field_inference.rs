//! Class fields without a written type whose initializer does not state it plainly
//! (`stats = { done: 0 }`, `max = limit(3)`, `next = (n: number) => n + 1`; velt_syntax
//! `parser/field_types.rs` handles the plain ones). As in TypeScript, such a field has the type
//! its initializer is checked to have, widened as a `let`'s (a `readonly` one's as a `const`'s).
//!
//! A class's fields are laid out while the program is collected, before any body can be checked.
//! So a check that meets such fields collects the program with them unknown, checks their
//! initializers alone ([`infer`]) and stops there: the check starts over with the types found
//! (`rounds`), kept in a form that holds in another context ([`Kept`]). An initializer that reads
//! another such field has that one checked first ([`demand`]); where it can't be, the next start
//! knows it. A field nothing more is found for is reported.
//!
//! A `static` field needs none of this: it is a module constant, typed by its initializer on
//! first use (`collect::constants`).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::anon::ShapeField;
use crate::body::asked_defaults::Candidate;
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, Nothing, TyId, TyKind};

/// How deep initializers that need other such fields are checked in one another; one deeper is
/// left to the next start.
const MAX_NESTED: usize = 32;
/// The most parts a type is kept with: one that refers to itself has no end written out.
const MAX_PARTS: u32 = 4096;

/// A type that means the same in another check of the program: named types by name, object
/// types and unions by what they are made of.
#[derive(Clone, Debug)]
enum Kept {
    /// A type with no parts (a number, a literal type, a type parameter of the class).
    Plain(TyKind),
    Named(String, Vec<Kept>),
    Iface(String, Vec<Kept>),
    Object(Vec<(ShapeField, Kept)>),
    Union(Vec<Kept>),
    /// The union of an alias that names itself (`crate::recursive_unions`), at these type
    /// arguments; `whole` false: without the `null` or `undefined` the alias has. The program
    /// declares its aliases in one order in every check.
    Alias {
        alias: u32,
        args: Vec<Kept>,
        whole: bool,
    },
    /// `T[]`, or (`readonly`) `readonly T[]`.
    Array {
        elem: Box<Kept>,
        readonly: bool,
    },
    /// `readonly [...fixed, ...rest[]]` (`crate::array_rest`), an array of `elem`.
    ArrayRest {
        elem: Box<Kept>,
        fixed: Vec<Kept>,
        rest: Box<Kept>,
    },
    Map(Box<Kept>, Box<Kept>),
    Tuple(Vec<Kept>),
    Option(Box<Kept>, Nothing),
    /// The same with `void` for `undefined` (`Types::void_unions`).
    OrVoid(Box<Kept>, Nothing),
    Promise(Box<Kept>, Box<Kept>),
    Shared(Box<Kept>),
    Ptr(Box<Kept>),
    Fn {
        params: Vec<Kept>,
        ret: Box<Kept>,
        throws: Box<Kept>,
        rest: bool,
    },
}

/// The types found by the checks before, by the span of the field's name.
#[derive(Clone, Default)]
pub(crate) struct Found {
    types: Rc<FxHashMap<Span, Kept>>,
    /// The functions with defaults in their initializers (`crate::body::asked_defaults`).
    functions: Rc<Vec<Candidate>>,
    /// The interfaces (by their span) whose values the program converts to their `Partial`,
    /// which is an interface then (`crate::synth_ifaces::partial`).
    partials: Rc<FxHashSet<Span>>,
    /// Whether the calls through `any` threw (`throws::any_calls`) as these of them were found, which
    /// may be in their types: found again in a check for which it is the other way round.
    told: Rc<FxHashMap<Span, bool>>,
}

impl Found {
    /// Does it say nothing a check doesn't begin with? (`told` only says of `types` how they were
    /// found.)
    pub(crate) fn is_none(&self) -> bool {
        let Found {
            types,
            functions,
            partials,
            told: _,
        } = self;
        types.is_empty() && functions.is_empty() && partials.is_empty()
    }
}

impl Found {
    /// The next check has callers leave out parameters of the functions `taken`: where one is in a
    /// field's initializer, it finds the types of the fields again.
    pub(crate) fn left_out(&mut self, taken: &[Span]) {
        if self.functions.iter().any(|f| taken.contains(&f.at)) {
            *self = Found {
                partials: self.partials.clone(),
                ..Found::default()
            };
        }
    }

    /// Is the type of the field at `at` to be found again in this check ([`Found::told`])?
    fn is_stale(&self, cx: &Ctx, at: Span) -> bool {
        self.told.get(&at).is_some_and(|&throw| match throw {
            true => cx.any_calls_off(),
            false => cx.any_calls_flagged(),
        })
    }
}

// std's unit is saved without: its classes have no such field.
impl crate::units::codec::Codec for Found {
    fn enc(&self, _: &mut crate::units::codec::Writer) {}
    fn dec(_: &mut crate::units::codec::Reader) -> Self {
        Found::default()
    }
}

/// A field whose type this check doesn't know.
#[derive(Clone)]
struct Pending<'m> {
    class: DefId,
    field: &'m ast::Field,
}

/// What checking a pending field's initializer gave.
#[derive(Clone)]
enum Checked {
    /// It is being checked: a field it needs that needs it has no type of its own.
    Now,
    Found(Kept),
    /// No type, with what it reported.
    Open(Vec<Diagnostic>),
}

/// This check's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct FieldInference<'m> {
    found: Found,
    pending: Vec<Pending<'m>>,
    /// While [`infer`] runs: what the pending fields' initializers gave, the one of a field not
    /// in there is not checked yet.
    checked: FxHashMap<Span, Checked>,
    subclasses: Subclasses,
    /// [`infer`] found more: the check starts over with this.
    next: Option<Found>,
    /// What the initializers no type was found for reported ([`report_errors`]).
    errors: Vec<Diagnostic>,
    /// The conversions to a `Partial` this check refused: the interface's span, the value's.
    partials: Vec<(Span, Span)>,
}

/// Is `f` written without a type its initializer states? The parser gives such a field an empty
/// type query at the initializer's place.
pub(crate) fn unstated(f: &ast::Field) -> bool {
    f.default.as_ref().is_some_and(|d| {
        d.span == f.ty.span && matches!(&f.ty.kind, ast::TypeExprKind::Query(p) if p.is_empty())
    })
}

/// Is `ty`, the type of a field of `module` with initializer `init`, the class of a `new C(…)`
/// without type arguments (the type the parser gives such a field) that takes some? They come
/// from the constructor's arguments (`new Map([["a", 1]])`).
pub(crate) fn lacks_args(cx: &Ctx, module: usize, ty: &ast::TypeExpr, init: &ast::Expr) -> bool {
    let mut init = init;
    while let ast::ExprKind::Paren(inner) = &init.kind {
        init = inner;
    }
    let (
        ast::ExprKind::New { class, args },
        ast::TypeExprKind::Named {
            path,
            args: written,
        },
    ) = (&init.kind, &ty.kind)
    else {
        return false;
    };
    if class.span != ty.span || args.is_empty() || !written.is_empty() {
        return false;
    }
    match cx.lookup_type_path_at(module, path, ty.span) {
        Some(Item::Def(d)) => cx.adt(d).is_some_and(|a| a.generics.len() > 0),
        // The built-in `Map` is no definition.
        _ => matches!(&path[..], [name] if name.name == "Map"),
    }
}

/// The next check of the program knows the types in `found`.
pub(crate) fn assume(cx: &mut Ctx, found: &Found) {
    cx.field_inference.found = found.clone();
    let left_out = &mut cx.objects.kept_literals.left_out;
    left_out.candidates.extend(found.functions.iter().cloned());
}

/// What the next check starts with, when this one stopped for it.
pub(crate) fn next(cx: &mut Ctx) -> Option<Found> {
    cx.field_inference.next.take()
}

/// Did this check stop to start over ([`next`])?
pub(crate) fn starts_over(cx: &Ctx) -> bool {
    cx.field_inference.next.is_some()
}

/// Does the program convert values of the interface at `iface` to its `Partial`, as a check before
/// found?
pub(crate) fn partial_converted(cx: &Ctx, iface: Span) -> bool {
    cx.field_inference.found.partials.contains(&iface)
}

/// Does the program convert values of any interface to its `Partial`? A `Partial` shows which of its
/// object's keys are there, so in such a program an object literal of an interface keeps an
/// optional member left out or deleted apart from one that holds `undefined`, and `in` and
/// `delete` through an interface ask the object.
pub(crate) fn any_partial_converted(cx: &Ctx) -> bool {
    !cx.field_inference.found.partials.is_empty()
}

/// A value of the interface at `iface` is converted to its `Partial` at `at`, an error unless the
/// check starts over ([`converted_partials`]).
pub(crate) fn note_partial(cx: &mut Ctx, iface: Span, at: Span) {
    cx.field_inference.partials.push((iface, at));
}

/// Once the bodies are checked: the check starts over with the interfaces whose conversions to
/// their `Partial` were refused, the errors of checks that were rolled back left out.
pub(crate) fn converted_partials(cx: &mut Ctx) {
    let noted = std::mem::take(&mut cx.field_inference.partials);
    if noted.is_empty() || starts_over(cx) {
        return;
    }
    let mut partials = (*cx.field_inference.found.partials).clone();
    let had = partials.len();
    let errors: FxHashSet<Span> = (cx.diags.iter().filter(|d| d.is_error()))
        .flat_map(|d| d.labels.iter().map(|l| l.span))
        .collect();
    partials.extend(
        (noted.iter())
            .filter(|(_, at)| errors.contains(at))
            .map(|(i, _)| *i),
    );
    if partials.len() > had {
        cx.field_inference.next = Some(Found {
            types: cx.field_inference.found.types.clone(),
            functions: cx.field_inference.found.functions.clone(),
            partials: Rc::new(partials),
            told: cx.field_inference.found.told.clone(),
        });
    }
}

/// The type of field `f` of `class`, declared in `module`, from its initializer ([`unstated`],
/// [`lacks_args`]): what the checks before found, else the error type until [`infer`].
pub(crate) fn field_type<'m>(
    cx: &mut Ctx<'m>,
    class: DefId,
    module: usize,
    f: &'m ast::Field,
) -> TyId {
    if let Some(t) = crate::field_literals::as_const_type(cx, f) {
        return t;
    }
    let found = cx.field_inference.found.clone();
    if let Some(t) = (found.types.get(&f.name.span))
        .filter(|_| !found.is_stale(cx, f.name.span))
        .and_then(|k| cx.read_kept(k, module))
    {
        // A function field may be assigned a closure that throws, as a `let` without a type.
        return cx.untyped_field_site(t, f.ty.span, module);
    }
    cx.field_inference.pending.push(Pending { class, field: f });
    cx.ty.error
}

/// Is there a field whose type is still to be found ([`infer`])?
pub(crate) fn any_pending(cx: &Ctx) -> bool {
    !cx.field_inference.pending.is_empty()
}

/// Once the program is collected: finds the types of the fields still unknown. When some were
/// found the check is to start over ([`starts_over`]); the others are reported otherwise.
pub(crate) fn infer(cx: &mut Ctx) {
    if cx.field_inference.pending.is_empty() {
        return;
    }
    for i in 0..cx.field_inference.pending.len() {
        check(cx, i);
    }
    let pending = std::mem::take(&mut cx.field_inference.pending);
    let mut checked = std::mem::take(&mut cx.field_inference.checked);
    let found = cx.field_inference.found.clone();
    let mut types: FxHashMap<Span, Kept> = (*found.types).clone();
    let mut told = (*found.told).clone();
    for at in pending.iter().map(|p| p.field.name.span) {
        if found.is_stale(cx, at) {
            types.remove(&at);
            told.remove(&at);
        }
    }
    // Known from the first of them on: the type one initializer commits (a `const`'s) is the one the
    // next reads.
    let dead = cx.fn_sites.any_now.dead;
    let throw = !dead && (cx.any_calls_flagged() || cx.fn_sites.any_now.live);
    let had = types.len();
    let mut open = vec![];
    for p in &pending {
        match checked.remove(&p.field.name.span) {
            Some(Checked::Found(k)) => {
                types.insert(p.field.name.span, k);
                if throw || dead || cx.any_calls_off() {
                    told.insert(p.field.name.span, throw);
                }
            }
            Some(Checked::Open(errors)) => open.push((p, errors)),
            Some(Checked::Now) | None => open.push((p, vec![])),
        }
    }
    // Each start finds a type at least, so there are no more of them than fields, and as many each
    // time the calls through `any` turn out to throw, or are left out.
    if types.len() > had {
        // Those of the fields found before too, which this check may not have looked at.
        let mut functions = cx.objects.kept_literals.left_out.candidates.clone();
        let known: FxHashSet<Span> = functions.iter().map(|f| f.at).collect();
        functions.extend((found.functions.iter().filter(|f| !known.contains(&f.at))).cloned());
        cx.field_inference.next = Some(Found {
            types: Rc::new(types),
            functions: Rc::new(functions),
            partials: cx.field_inference.found.partials.clone(),
            told: Rc::new(told),
        });
        return;
    }
    for (p, errors) in open {
        if errors.iter().any(|d| d.is_error()) {
            cx.field_inference.errors.extend(errors);
            continue;
        }
        let name = &p.field.name.name;
        cx.err(
            format!(
                "cannot infer the type of field `{name}` from its initializer; write `{name}: T = ...`"
            ),
            p.field.ty.span,
        );
    }
}

/// Checks the initializer of pending field `i`, unless it was or is being checked.
fn check(cx: &mut Ctx, i: usize) {
    let p = cx.field_inference.pending[i].clone();
    let at = p.field.name.span;
    if cx.field_inference.checked.contains_key(&at) {
        return;
    }
    cx.field_inference.checked.insert(at, Checked::Now);
    let from = cx.diags.len();
    let depth = std::mem::take(&mut cx.fn_value_depth);
    let found = type_of(cx, &p);
    cx.fn_value_depth = depth;
    // The initializer is checked again, with the type found or as one with errors.
    let errors = cx.diags.split_off(from);
    let result = match found {
        Some(k) => Checked::Found(k),
        None => Checked::Open(errors),
    };
    cx.field_inference.checked.insert(at, result);
}

/// An initializer [`infer`] checks, or a function it calls, reads field `name` of class `d`, whose
/// type is not known: when it is a pending one, its own initializer is checked first. Whether the
/// field may have a type now.
pub(crate) fn demand(cx: &mut Ctx, d: DefId, name: &str) -> bool {
    let nested = cx.field_inference.checked.values();
    let nested = nested.filter(|c| matches!(c, Checked::Now)).count();
    if nested == 0 || nested > MAX_NESTED {
        return false;
    }
    let field = cx.adt(d).into_iter().flat_map(|a| &a.fields);
    let Some(at) = field.filter(|f| f.name == name).map(|f| f.span).next() else {
        return false;
    };
    let mut pending = cx.field_inference.pending.iter();
    let Some(i) = pending.position(|p| p.field.name.span == at) else {
        return false;
    };
    if cx.field_inference.checked.contains_key(&at) {
        return false;
    }
    check(cx, i);
    matches!(cx.field_inference.checked.get(&at), Some(Checked::Found(_)))
}

/// Reports the errors of initializers without a type that their check as a field's value, once
/// the bodies are checked, did not find again (it expects a type: `[]` alone has none).
pub(crate) fn report_errors(cx: &mut Ctx) {
    for d in std::mem::take(&mut cx.field_inference.errors) {
        let same = |x: &Diagnostic| {
            let at = |d: &Diagnostic| d.labels.first().map(|l| l.span);
            x.message == d.message && at(x) == at(&d)
        };
        if !cx.all_diags().any(same) {
            cx.diags.push(d);
        }
    }
}

/// The type the initializer of `p` is checked to have; the field has it for the initializers
/// checked after it.
fn type_of(cx: &mut Ctx, p: &Pending) -> Option<Kept> {
    let init = p.field.default.as_ref()?;
    let ty = crate::body::field_init_type(cx, p.class, p.field, init);
    if cx.ty.has_error(ty) {
        return None;
    }
    let kept = cx.keep_type(ty, &mut { MAX_PARTS })?;
    let at = p.field.name.span;
    let module = cx.adt(p.class)?.module;
    let ty = cx.read_kept(&kept, module)?;
    for f in (cx.adt_mut(p.class).fields.iter_mut()).filter(|f| f.span == at) {
        (f.ty, f.declared) = (ty, ty);
    }
    let mut subclasses = std::mem::take(&mut cx.field_inference.subclasses);
    subclasses.give(cx, p.class, at, ty);
    cx.field_inference.subclasses = subclasses;
    Some(kept)
}

/// The direct subclasses of each class. A subclass's fields were copied from its base class while
/// their types were unknown.
#[derive(Clone, Default)]
struct Subclasses {
    of: FxHashMap<DefId, Vec<DefId>>,
    /// The definitions looked at: checking an initializer may add classes.
    seen: usize,
}

impl Subclasses {
    /// Gives the copies of the field at `at` below `class` its type `ty`, with the type arguments
    /// each class has for its base class.
    fn give(&mut self, cx: &mut Ctx, class: DefId, at: Span, ty: TyId) {
        // A class of a finished unit, std's or a package's, extends none of the program's.
        self.seen = self.seen.max(cx.unit_base as usize);
        while self.seen < cx.info.len() {
            let d = DefId(self.seen as u32);
            self.seen += 1;
            if let Some((above, _)) = cx.adt(d).and_then(|a| a.base).and_then(|b| cx.class_of(b)) {
                self.of.entry(above).or_default().push(d);
            }
        }
        let mut work = vec![(class, ty)];
        while let Some((above, ty)) = work.pop() {
            for &d in self.of.get(&above).into_iter().flatten() {
                let base = cx.adt(d).and_then(|a| a.base);
                let Some((_, args)) = base.and_then(|b| cx.class_of(b)) else {
                    continue;
                };
                let ty = cx.subst(ty, &args);
                for f in (cx.adt_mut(d).fields.iter_mut()).filter(|f| f.span == at) {
                    (f.ty, f.declared) = (ty, ty);
                }
                work.push((d, ty));
            }
        }
    }
}

impl Ctx<'_> {
    /// `t` in a form another check of the program reads ([`Ctx::read_kept`]). `None`: a type
    /// that can't be written so.
    fn keep_type(&mut self, t: TyId, left: &mut u32) -> Option<Kept> {
        *left = left.checked_sub(1)?;
        if let Some(k) = self.recursive_kept(t, left) {
            return Some(k);
        }
        Some(match self.ty.kind(t).clone() {
            // What a function type's site holds is found again (`untyped_let_site`).
            _ if self.is_err_var(t) => Kept::Plain(TyKind::Never),
            TyKind::Error | TyKind::Op(..) | TyKind::Result(..) => return None,
            k @ (TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Symbol
            | TyKind::Simd(_)
            | TyKind::Literal(_)
            | TyKind::Param(_)) => Kept::Plain(k),
            TyKind::Array(e) => {
                let elem = self.boxed(e, left)?;
                match self.ty.array_rest_of(t).cloned() {
                    Some((fixed, rest)) => Kept::ArrayRest {
                        elem,
                        fixed: self.all_kept(&fixed, left)?,
                        rest: self.boxed(rest, left)?,
                    },
                    None => Kept::Array {
                        elem,
                        readonly: self.ty.is_readonly_array(t),
                    },
                }
            }
            TyKind::Map(k, v) => Kept::Map(self.boxed(k, left)?, self.boxed(v, left)?),
            TyKind::Tuple(ts) => Kept::Tuple(self.all_kept(&ts, left)?),
            TyKind::Option(of, n) if self.ty.is_void_union(t) => {
                Kept::OrVoid(self.boxed(of, left)?, n)
            }
            TyKind::Option(t, n) => Kept::Option(self.boxed(t, left)?, n),
            TyKind::Promise(v, e) => Kept::Promise(self.boxed(v, left)?, self.boxed(e, left)?),
            TyKind::Shared(t) => Kept::Shared(self.boxed(t, left)?),
            TyKind::Ptr(t) => Kept::Ptr(self.boxed(t, left)?),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => Kept::Fn {
                params: self.all_kept(&params, left)?,
                ret: self.boxed(ret, left)?,
                throws: self.boxed(throws, left)?,
                rest,
            },
            TyKind::Closure(d) => {
                let throws = crate::throws::throws_now(self, d, &[]);
                let t = crate::throws::closure_type(self, d, throws);
                self.keep_type(t, left)?
            }
            TyKind::Dyn(d, args) => {
                let name = self.kept_name(d)?;
                Kept::Iface(name, self.all_kept(&args, left)?)
            }
            TyKind::Adt(d, args) => {
                if let Some(ms) = self.union_members(t) {
                    return Some(Kept::Union(self.all_kept(&ms, left)?));
                }
                match self.adt(d).is_some_and(|a| a.kind == AdtKind::Anon) {
                    true => {
                        let fields = self.adt(d)?.fields.clone();
                        let mut out = vec![];
                        for f in &fields {
                            let f = crate::anon::shape_field(f);
                            let ty = self.subst(f.ty, &args);
                            let k = self.keep_type(ty, left)?;
                            out.push((f, k));
                        }
                        Kept::Object(out)
                    }
                    false => Kept::Named(self.kept_name(d)?, self.all_kept(&args, left)?),
                }
            }
        })
    }

    /// `t` as the recursive union alias it is, if it is one.
    fn recursive_kept(&mut self, t: TyId, left: &mut u32) -> Option<Kept> {
        let union = |k: &TyKind| matches!(k, TyKind::Adt(..) | TyKind::Option(..));
        if !union(self.ty.kind(t)) {
            return None;
        }
        let plain = self.recursive_unions.iter();
        let plain = plain.filter_map(|(&a, &u)| Some((a, vec![], u?)));
        let generic = self.recursive_union_insts.iter();
        let generic = generic.map(|((a, args), &u)| (*a, args.clone(), u));
        // Two aliases of one union are one type: the first declared, in every check.
        let (alias, args, u) = (plain.chain(generic))
            .filter(|&(.., u)| u == t || self.ty.core(u) == Some(t))
            .min_by_key(|&(a, _, u)| (u != t, a))?;
        Some(Kept::Alias {
            alias,
            args: self.all_kept(&args, left)?,
            whole: u == t,
        })
    }

    fn boxed(&mut self, t: TyId, left: &mut u32) -> Option<Box<Kept>> {
        self.keep_type(t, left).map(Box::new)
    }

    fn all_kept(&mut self, ts: &[TyId], left: &mut u32) -> Option<Vec<Kept>> {
        ts.iter().map(|&t| self.keep_type(t, left)).collect()
    }

    /// The qualified name of type `d`. The std module of one loaded only during this check is
    /// asked for up front: the next check collects the fields before it would load it.
    fn kept_name(&mut self, d: DefId) -> Option<String> {
        let (name, module) = match self.info.get(d.0 as usize)? {
            DefInfo::Adt(a) => (a.qual_name.clone(), Some(a.module)),
            DefInfo::Enum(e) => (e.qual_name.clone(), None),
            DefInfo::Iface(i) => (i.qual_name.clone(), Some(i.module)),
            _ => return None,
        };
        let added = (self.added_defs.iter()).any(|&(from, to)| (from..to).contains(&d.0));
        let std = module.map(|m| &self.modules[m]).filter(|m| m.is_std);
        if let (true, Some(m), Some(l)) = (added, std, self.loads) {
            l.kept.refuse_served(&m.path);
        }
        Some(name)
    }

    /// The type kept as `k`, in this check. `None`: this check doesn't have a type it names.
    fn read_kept(&mut self, k: &Kept, module: usize) -> Option<TyId> {
        let kind = match k {
            Kept::Plain(k) => k.clone(),
            Kept::Named(n, args) => {
                let d = self.kept_def(n, |i| matches!(i, DefInfo::Adt(_) | DefInfo::Enum(_)))?;
                TyKind::Adt(d, self.all_read_kept(args, module)?)
            }
            Kept::Iface(n, args) => {
                let d = self.kept_def(n, |i| matches!(i, DefInfo::Iface(_)))?;
                TyKind::Dyn(d, self.all_read_kept(args, module)?)
            }
            Kept::Object(fields) => {
                let mut out = vec![];
                for (f, k) in fields {
                    let ty = self.read_kept(k, module)?;
                    out.push(ShapeField { ty, ..f.clone() });
                }
                return Some(self.anon_type_with(&out, module));
            }
            Kept::Union(ms) => {
                let ms = self.all_read_kept(ms, module)?;
                return Some(self.union_of(&ms, false, Span::DUMMY));
            }
            Kept::Alias { alias, args, whole } => {
                let args = self.all_read_kept(args, module)?;
                let t = self.recursive_union(*alias, args, Span::DUMMY)?;
                return match whole {
                    true => Some(t),
                    false => self.ty.core(t),
                };
            }
            Kept::Array { elem, readonly } => {
                let elem = self.read_kept(elem, module)?;
                if *readonly {
                    return Some(self.ty.readonly_array(elem));
                }
                TyKind::Array(elem)
            }
            Kept::ArrayRest { elem, fixed, rest } => {
                let elem = self.read_kept(elem, module)?;
                let fixed = self.all_read_kept(fixed, module)?;
                let rest = self.read_kept(rest, module)?;
                return Some(self.ty.array_rest(elem, (fixed, rest)));
            }
            Kept::Map(k, v) => TyKind::Map(self.read_kept(k, module)?, self.read_kept(v, module)?),
            Kept::Tuple(ts) => TyKind::Tuple(self.all_read_kept(ts, module)?),
            Kept::Option(t, n) => TyKind::Option(self.read_kept(t, module)?, *n),
            Kept::OrVoid(t, n) => {
                let of = self.read_kept(t, module)?;
                let plain = self.ty.intern(TyKind::Option(of, *n));
                return Some(self.ty.void_union(plain));
            }
            Kept::Promise(v, e) => {
                TyKind::Promise(self.read_kept(v, module)?, self.read_kept(e, module)?)
            }
            Kept::Shared(t) => TyKind::Shared(self.read_kept(t, module)?),
            Kept::Ptr(t) => TyKind::Ptr(self.read_kept(t, module)?),
            Kept::Fn {
                params,
                ret,
                throws,
                rest,
            } => TyKind::FnPtr {
                params: self.all_read_kept(params, module)?,
                ret: self.read_kept(ret, module)?,
                throws: self.read_kept(throws, module)?,
                rest: *rest,
            },
        };
        Some(self.ty.intern(kind))
    }

    fn all_read_kept(&mut self, ks: &[Kept], module: usize) -> Option<Vec<TyId>> {
        ks.iter().map(|k| self.read_kept(k, module)).collect()
    }

    /// The type definition named `name` that `is` accepts: the first there is.
    fn kept_def(&self, name: &str, is: impl Fn(&DefInfo) -> bool) -> Option<DefId> {
        let named = |i: &DefInfo| is(i) && type_named(i, name);
        let first = match self.unit_type(name, self.unit_base) {
            UnitType::At(d) if named(&self.info[d.0 as usize]) => return Some(d),
            UnitType::At(_) | UnitType::Unknown => 0,
            UnitType::None => self.unit_base,
        };
        let at = (self.info.iter().skip(first as usize)).position(named)?;
        Some(DefId(first + at as u32))
    }

    /// Where a finished unit has the type named `name`: among the definitions before `end`, each
    /// decoded when it is read, so a name is looked up in the module it begins with.
    fn unit_type(&self, name: &str, end: u32) -> UnitType {
        if end == 0 {
            return UnitType::Unknown;
        }
        // The root module's names say no module, and it is no unit's.
        let Some((module, own)) = name.split_once("::") else {
            return UnitType::None;
        };
        // A unit has std and maybe packages, no module of the program itself: one of a package goes
        // before one of the program that is called the same, as its definitions do.
        let of_path = |dependency: bool| {
            let mut all = self.modules.iter();
            all.position(|m| m.path == module && m.is_dependency() == dependency)
        };
        let library = match velt_common::std_modules::is_std(module) {
            true => crate::collect::exports::std_module(self, module),
            false => of_path(true),
        };
        match library.and_then(|m| self.scopes[m].items.get(own)) {
            Some(Item::Def(d)) if d.0 < end => UnitType::At(*d),
            None if library.is_none() && of_path(false).is_some() => UnitType::None,
            _ => UnitType::Unknown,
        }
    }
}

/// What [`Ctx::unit_type`] says of a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnitType {
    /// The definition its module has under it.
    At(DefId),
    /// It is no definition of a unit.
    None,
    /// Any definition may have it.
    Unknown,
}

/// Is `i` a type definition that types are kept by the name of, and is that `name`?
fn type_named(i: &DefInfo, name: &str) -> bool {
    match i {
        DefInfo::Adt(a) => a.qual_name == name && a.kind != AdtKind::Anon,
        DefInfo::Enum(e) => e.qual_name == name && !e.is_union,
        DefInfo::Iface(i) => i.qual_name == name,
        _ => false,
    }
}

#[cfg(test)]
#[path = "field_inference_tests.rs"]
mod tests;
