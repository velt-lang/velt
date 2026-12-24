//! Class fields without a written type whose initializer does not state it plainly
//! (`stats = { done: 0 }`, `max = limit(3)`, `next = (n: number) => n + 1`; velt_syntax
//! `parser/field_types.rs` handles the plain ones). As in TypeScript, such a field has the type
//! its initializer is checked to have, widened as a `let`'s (a `readonly` one's as a `const`'s).
//!
//! A class's fields are laid out while the program is collected, before any body can be checked.
//! So a check that meets such fields collects the program with them unknown, checks their
//! initializers alone ([`infer`]) and stops there: the check starts over with the types found
//! (`rounds`), kept in a form that holds in another context ([`Kept`]). An initializer that needs
//! another such field takes one more start. A field nothing more is found for is reported.
//!
//! A `static` field needs none of this: it is a module constant, typed by its initializer on
//! first use (`collect::constants`).

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::anon::ShapeField;
use crate::body::switch::cases::strip_parens;
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, LitValue, Nothing, TyId, TyKind};

/// How many times a check starts over for fields whose initializers need other such fields.
const MAX_STARTS: u32 = 16;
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
    Array(Box<Kept>),
    Map(Box<Kept>, Box<Kept>),
    Tuple(Vec<Kept>),
    Option(Box<Kept>, Nothing),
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
    starts: u32,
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

/// This check's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct FieldInference<'m> {
    found: Found,
    pending: Vec<Pending<'m>>,
    /// [`infer`] found more: the check starts over with this.
    next: Option<Found>,
    /// What the initializers no type was found for reported ([`report_errors`]).
    errors: Vec<Diagnostic>,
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
}

/// What the next check starts with, when this one stopped for it.
pub(crate) fn next(cx: &mut Ctx) -> Option<Found> {
    cx.field_inference.next.take()
}

/// Did this check stop to start over ([`next`])?
pub(crate) fn starts_over(cx: &Ctx) -> bool {
    cx.field_inference.next.is_some()
}

/// The type of field `f` of `class`, declared in `module`, from its initializer ([`unstated`],
/// [`lacks_args`]): what the checks before found, else the error type until [`infer`].
pub(crate) fn field_type<'m>(
    cx: &mut Ctx<'m>,
    class: DefId,
    module: usize,
    f: &'m ast::Field,
) -> TyId {
    if let Some(t) = as_const_type(cx, f) {
        return t;
    }
    let known = cx.field_inference.found.types.clone();
    if let Some(t) = known
        .get(&f.name.span)
        .and_then(|k| cx.read_kept(k, module))
    {
        // A function field may be assigned a closure that throws, as a `let` without a type.
        return cx.untyped_let_site(t, f.ty.span, module);
    }
    cx.field_inference.pending.push(Pending { class, field: f });
    cx.ty.error
}

/// The literal type of `kind = "circle" as const`, where the program needs it
/// (`crate::body::kept_literals`); else `None`, a `string` as any value under an `as const` is.
fn as_const_type(cx: &mut Ctx, f: &ast::Field) -> Option<TyId> {
    let (v, at) = as_const_value(cx, f)?;
    if cx.keeps_literals(at) {
        return Some(cx.lit_type(v));
    }
    cx.note_kept_candidate(at, vec![v]);
    None
}

/// The literal of field `kind = "circle" as const`, and where it is written. Not of a `readonly`
/// one, which has its type in any program.
fn as_const_value(cx: &mut Ctx, f: &ast::Field) -> Option<(LitValue, Span)> {
    let ast::ExprKind::Cast { expr, ty } = &strip_parens(f.default.as_ref()?).kind else {
        return None;
    };
    if f.readonly || !crate::body::expr::member::is_as_const(ty) {
        return None;
    }
    let lit = strip_parens(expr);
    let v = cx.lit_value_of(&crate::body::narrow::literal_of(lit)?, lit.span)?;
    Some((v, lit.span))
}

impl Ctx<'_> {
    /// A member of `t` is missing, a union no test has narrowed: of classes told apart by fields
    /// `kind = "a" as const`, those have their literal types in the next check
    /// (`crate::body::kept_literals`).
    pub(crate) fn ask_told_apart(&mut self, t: TyId) {
        let inner = self.ty.core(t).unwrap_or(t);
        for m in self.union_members(inner).unwrap_or_default() {
            let TyKind::Adt(d, _) = *self.ty.kind(m) else {
                continue;
            };
            let decl = self.adt(d).and_then(|a| a.decl.get());
            for f in decl.into_iter().flat_map(|c| &c.fields) {
                if let Some((v, _)) = as_const_value(self, f) {
                    self.ask_literal(v);
                }
            }
        }
    }
}

/// Once the program is collected: finds the types of the fields still unknown. When some were
/// found the check is to start over ([`starts_over`]); the others are reported otherwise.
pub(crate) fn infer(cx: &mut Ctx) {
    let pending = std::mem::take(&mut cx.field_inference.pending);
    if pending.is_empty() {
        return;
    }
    let mut types: FxHashMap<Span, Kept> = (*cx.field_inference.found.types).clone();
    let had = types.len();
    let mut open = vec![];
    for p in &pending {
        let from = cx.diags.len();
        let found = type_of(cx, p);
        // The initializer is checked again, with the type found or as one with errors.
        let errors = cx.diags.split_off(from);
        match found {
            Some(k) => drop(types.insert(p.field.name.span, k)),
            None => open.push((p, errors)),
        }
    }
    let starts = cx.field_inference.found.starts + 1;
    if types.len() > had && starts <= MAX_STARTS {
        cx.field_inference.next = Some(Found {
            types: Rc::new(types),
            starts,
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

/// Reports the errors of initializers without a type that their check as a field's value, once
/// the bodies are checked, did not find again (it expects a type: `[]` alone has none).
pub(crate) fn report_errors(cx: &mut Ctx) {
    for d in std::mem::take(&mut cx.field_inference.errors) {
        let same = |x: &Diagnostic| {
            let at = |d: &Diagnostic| d.labels.first().map(|l| l.span);
            x.message == d.message && at(x) == at(&d)
        };
        if !cx.diags.iter().any(same) {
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
    if let Some(f) = (cx.adt_mut(p.class).fields.iter_mut()).find(|f| f.span == at) {
        (f.ty, f.declared) = (ty, ty);
    }
    let holds = |i: &DefInfo| matches!(i, DefInfo::Adt(a) if a.base.is_some() && a.fields.iter().any(|f| f.span == at));
    let subclasses: Vec<DefId> = (cx.info.iter().enumerate())
        .filter(|(_, i)| holds(i))
        .map(|(i, _)| DefId(i as u32))
        .collect();
    for d in subclasses {
        let Some(ty) = inherited_type(cx, d, p.class, ty) else {
            continue;
        };
        if let Some(f) = (cx.adt_mut(d).fields.iter_mut()).find(|f| f.span == at) {
            (f.ty, f.declared) = (ty, ty);
        }
    }
    Some(kept)
}

/// The type a field of `class` of type `ty` has in `d`, a class below it: a subclass's fields
/// were copied from its base class while the type was unknown.
fn inherited_type(cx: &mut Ctx, d: DefId, class: DefId, ty: TyId) -> Option<TyId> {
    let base = cx.adt(d)?.base?;
    let (above, args) = cx.class_of(base)?;
    let ty = match above == class {
        true => ty,
        false => inherited_type(cx, above, class, ty)?,
    };
    Some(cx.subst(ty, &args))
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
            TyKind::Array(e) => Kept::Array(self.boxed(e, left)?),
            TyKind::Map(k, v) => Kept::Map(self.boxed(k, left)?, self.boxed(v, left)?),
            TyKind::Tuple(ts) => Kept::Tuple(self.all_kept(&ts, left)?),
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
            Kept::Array(e) => TyKind::Array(self.read_kept(e, module)?),
            Kept::Map(k, v) => TyKind::Map(self.read_kept(k, module)?, self.read_kept(v, module)?),
            Kept::Tuple(ts) => TyKind::Tuple(self.all_read_kept(ts, module)?),
            Kept::Option(t, n) => TyKind::Option(self.read_kept(t, module)?, *n),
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

    /// The type definition named `name` that `is` accepts.
    fn kept_def(&self, name: &str, is: impl Fn(&DefInfo) -> bool) -> Option<DefId> {
        let named = |i: &DefInfo| match i {
            DefInfo::Adt(a) => a.qual_name == name && a.kind != AdtKind::Anon,
            DefInfo::Enum(e) => e.qual_name == name && !e.is_union,
            DefInfo::Iface(i) => i.qual_name == name,
            _ => false,
        };
        let at = (self.info.iter()).position(|i| is(i) && named(i))?;
        Some(DefId(at as u32))
    }
}
