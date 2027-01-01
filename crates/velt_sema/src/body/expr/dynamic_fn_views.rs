//! Conversions from `any` to a function type that lowering makes inside another conversion
//! (#1935): a function held by a record's or an object's member converted to an object type
//! (`slots.default`, stored as `(scopedProps?: any) => any[]` and read as `() => VNode[]`), or
//! an element of an array of functions. Lowering converts such members itself (velt_vir
//! `any_record.rs`, `any_object_fill.rs`, array views), where the value is a function of
//! another type than the target. TypeScript accepts it (a function with optional parameters is
//! one with fewer, `any[]` is any array), and Node calls the function as it is.
//!
//! So sema makes, once per such function type `T`, the function `(f: any) => T` returning the
//! closure a direct conversion makes (`FnCx::dynamic_as_fn`): it calls `f` through `any`, with
//! the arguments it is given (extra ones dropped, missing ones `undefined`), and converts the
//! result to `T`'s. Lowering calls it when the value is a function of another type
//! (`hir::Program::any_fn_views`); the closure is made at the conversion, so a call of the
//! converted function costs one call through `any`. A result no `any` converts to: a function
//! that differs from `T` in what it throws alone is called directly (`dynamic_same_fn`).
//!
//! A generator type has such a function too (#5864): it passes the values of the generator `f`
//! holds through a generator of the type (`dynamic_generator.rs`).

pub(super) mod method;

use std::collections::hash_map::Entry;

use velt_common::Span;

use crate::body::{FnCx, Frame, LocalKind};
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, ParamSig};
use crate::fn_types::{IS, NEW};
use crate::hir::{self, AdtKind, Def, DefId, ExprKind as H, PassMode, TyId, TyKind, UseMode};
use crate::resolve::TyEnv;

/// The function types lowering may convert a dynamic value to inside another conversion, and
/// their conversion functions (module docs).
#[derive(Clone, Default)]
pub(crate) struct FnViews {
    /// Each function type seen, with its conversion function once made (`None`: it has none,
    /// lowering keeps the exact check).
    pub made: rustc_hash::FxHashMap<TyId, Option<DefId>>,
    /// The types among them that the program's own code converts to, also where a package's, which
    /// may be dead code, did before it and has the function in its module.
    pub own: rustc_hash::FxHashSet<TyId>,
    /// Types seen and not made yet, with the module and the span of the conversion.
    pub pending: Vec<(TyId, usize, Span)>,
    /// The types of object literals' methods using `this` that a write through `any` may replace, with
    /// the function that makes one of what is written ([`method`]).
    pub methods: rustc_hash::FxHashMap<TyId, Option<DefId>>,
    /// A target written with type parameters holds a function type (`o as { list: () => T[] }`
    /// in `read<T>`): the module of the first one, not std's where another has one. Its
    /// instantiations are found once every body is checked ([`make_fn_views`]).
    pub generic: Option<usize>,
    /// A conversion function calls std's generator helpers (`dynamic_generator.rs`), which no
    /// code before it reached: their bodies are to be checked.
    pub generators: bool,
}

impl FnViews {
    /// The conversion functions made, in order (`hir::Program::any_fn_views`).
    pub(crate) fn into_program(self) -> Vec<DefId> {
        let made = self.made.into_values().chain(self.methods.into_values());
        let mut out: Vec<DefId> = made.flatten().collect();
        out.sort_unstable_by_key(|d| d.0);
        out
    }
}

/// How deep the member types of a conversion's target are looked through.
const DEPTH: u32 = 8;

impl FnCx<'_, '_> {
    /// Note the function types among the members of `exp`, the target of a conversion of a
    /// dynamic value (module docs): the fields of an object type, the elements of an array or
    /// tuple, the values of a record, the members of a union or option. `exp` itself is converted
    /// here (`dynamic_as_fn`), unless it is a type parameter of the program's code, which may be a
    /// function type where it is instantiated (#5708).
    pub(super) fn note_fn_views(&mut self, exp: TyId, span: Span) {
        self.cx.note_fn_views_in(exp, self.module, span);
        let t = self.cx.ty.core(exp).unwrap_or(exp);
        if matches!(self.cx.ty.kind(t), TyKind::Param(_)) && !self.cx.scopes[self.module].is_std {
            self.cx.note_generic_fn_view(self.module);
        }
    }

    /// [`Self::note_fn_views`] of a conversion lowering makes itself, `exp` included.
    pub(super) fn note_read_fn(&mut self, exp: TyId, span: Span) {
        self.note_fn_views(exp, span);
        if matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. }) && !self.cx.has_type_params(exp) {
            self.cx.note_fn_view(exp, self.module, span);
        }
    }
}

impl Ctx<'_> {
    pub(crate) fn note_fn_views_in(&mut self, exp: TyId, module: usize, span: Span) {
        for t in self.fn_members(exp) {
            if self.has_type_params(t) {
                self.note_generic_fn_view(module);
            } else {
                self.note_fn_view(t, module, span);
            }
        }
    }

    /// The generator types a value of type `t` holds one of when it is converted from `any`: `t`
    /// itself, or those among its members.
    pub(super) fn generators_in(&mut self, t: TyId) -> Vec<TyId> {
        let found = self.converted_in(t, Parts::Generators);
        found
            .into_iter()
            .filter(|g| self.is_generator(*g))
            .collect()
    }

    fn is_generator(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _) if self.is_generator_class(*d))
    }

    /// Note a target with type parameters that holds a function type (`FnViews::generic`).
    fn note_generic_fn_view(&mut self, module: usize) {
        let first = self.fn_views.generic;
        if first.is_none_or(|m| self.modules[m].is_std) {
            self.fn_views.generic = Some(module);
        }
    }

    /// The conversion functions made that are live once live code has the function type they
    /// give, or that the program's own code makes too (`FnViews::own`): those of conversions in std
    /// and in packages the program depends on, whose definitions are live only where something
    /// reaches them (`lazy_std::live_roots`). Lowering does, where it makes the conversion.
    pub(crate) fn library_fn_views(&self) -> impl Iterator<Item = (TyId, DefId)> + '_ {
        let library = |d: DefId| {
            let m = self.modules[self.fn_info(d).module];
            m.is_std || m.is_dependency()
        };
        (self.fn_views.made.iter())
            .filter_map(|(t, d)| Some((*t, (*d)?)))
            .filter(move |(_, d)| library(*d))
    }

    /// Note the function type `t`, which lowering may convert a dynamic value to (module docs),
    /// for a conversion at `span` in `module`. Its conversion function calls the value through
    /// `any`, which makes every method of a live class live (`lazy_std`): known here, while bodies
    /// are checked. The function is made after them, when that has the program checked again.
    pub(super) fn note_fn_view(&mut self, t: TyId, module: usize, span: Span) {
        if !self.modules[module].is_std && !self.modules[module].is_dependency() {
            self.fn_views.own.insert(t);
        }
        if let Entry::Vacant(e) = self.fn_views.made.entry(t) {
            e.insert(None);
            self.fn_views.pending.push((t, module, span));
        } else if !self.view_again(t) {
            return;
        } else if let Some(p) = self.fn_views.pending.iter_mut().find(|p| p.0 == t) {
            (p.1, p.2) = (module, span);
        }
        let by = self.checking.last().copied();
        self.note_dyn_members_in(module, by);
    }

    /// The function types among the members of `t` (`note_fn_views`), not `t` itself, and the
    /// overload sets and generator types, `t` itself included (lowering converts to one with its
    /// function).
    fn fn_members(&mut self, t: TyId) -> Vec<TyId> {
        let mut out = self.converted_in(t, Parts::Generators);
        if matches!(self.ty.kind(t), TyKind::FnPtr { .. }) {
            out.retain(|f| *f != t);
        }
        out
    }

    /// The function types a value of type `t` converts to one of when it is converted from
    /// `any`: `t` itself, or those among its members (`note_fn_views`).
    pub(crate) fn fn_types_in(&mut self, t: TyId) -> Vec<TyId> {
        self.converted_in(t, Parts::Functions)
    }

    /// The promise types a value of type `t` holds one of when it is converted from `any`: `t`
    /// itself, or those among its members.
    pub(crate) fn promises_in(&mut self, t: TyId) -> Vec<TyId> {
        self.converted_in(t, Parts::Promises)
    }

    /// The object types a value of type `t` holds one of when it is converted from `any`: `t`
    /// itself, and those among its members.
    pub(super) fn objects_in(&mut self, t: TyId) -> Vec<TyId> {
        let mut out = self.converted_in(t, Parts::Objects);
        out.retain(|t| self.view_object(*t));
        out
    }

    /// The types among `t` and its members that `parts` asks for.
    fn converted_in(&mut self, t: TyId, parts: Parts) -> Vec<TyId> {
        let promises = parts == Parts::Promises;
        let (mut out, mut seen) = (vec![], vec![]);
        let mut work = vec![(t, 0)];
        while let Some((t, depth)) = work.pop() {
            if depth > DEPTH || seen.contains(&t) {
                continue;
            }
            seen.push(t);
            // An overload set, or a generic function type, is made from the one function by its
            // own conversion function.
            if self.is_overload_set(t) || self.is_generic_fn(t) {
                out.extend((!promises).then_some(t));
                continue;
            }
            if parts == Parts::Generators && self.is_generator(t) {
                out.push(t);
                continue;
            }
            let inner: Vec<TyId> = match self.ty.kind(t).clone() {
                // A type its arguments decide (`T & { $set(v: T): void }`): its instances' own.
                TyKind::Op(..) if self.has_type_params(t) => {
                    out.extend((!promises).then_some(t));
                    continue;
                }
                TyKind::FnPtr { .. } => {
                    out.extend((!promises).then_some(t));
                    continue;
                }
                TyKind::Promise(..) if promises => {
                    out.push(t);
                    continue;
                }
                TyKind::Array(x) | TyKind::Option(x, _) => vec![x],
                TyKind::Tuple(xs) => xs,
                // A record's values (`any as Record<string, F>`).
                TyKind::Adt(d, args) if self.prelude_adt("Record") == Some(d) => {
                    args.get(1).copied().into_iter().collect()
                }
                TyKind::Adt(d, args) => match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) if a.kind != AdtKind::Class => {
                        out.extend((parts == Parts::Objects).then_some(t));
                        // Not a constructor type's (`new () => T`): a class is no function that is
                        // called through `any`, and its own fields aren't read by a name.
                        let fields: Vec<TyId> = (a.fields.iter())
                            .filter(|f| ![NEW, IS].contains(&f.name.as_str()))
                            .map(|f| f.ty)
                            .collect();
                        fields.iter().map(|f| self.subst(*f, &args)).collect()
                    }
                    _ => self.union_members(t).unwrap_or_default(),
                },
                _ => vec![],
            };
            work.extend(inner.into_iter().map(|x| (x, depth + 1)));
        }
        out
    }
}

/// The conversion functions (module docs), then the adapters to generic interfaces and the
/// object types' interface impls of the conversions recorded so far, those in the conversion
/// functions' bodies included (an interface result, `get: () => Item`), then the conversion
/// functions those two noted.
pub(crate) fn make_dynamic_impls(cx: &mut Ctx) {
    super::dynamic_write_views::note(cx);
    refuse_in_unit(cx);
    make_fn_views(cx);
    super::iface_adapt_dynamic::make_dynamic_iface_adapters(cx);
    crate::object_ifaces::make_dynamic_object_impls(cx);
    cx.make_partial_impls();
    make_fn_views(cx);
    crate::fn_hiding::settle_entries(cx);
    // Before the passes that see every body (`lazy_std::finish_live`).
    if std::mem::take(&mut cx.fn_views.generators) {
        crate::body::lazy_std::reach(cx);
    }
}

/// A conversion function asks for each function type the program holds as `any` and for those it
/// widens, and a generic target is converted to at the program's types: packages that convert so
/// are not checked in std's unit, before there is a program (`units::at`). The check of a program notes it
/// of the packages with it.
fn refuse_in_unit(cx: &Ctx) {
    use crate::units::at::{self, VIEWS};
    let views = &cx.fn_views;
    let pending = views.pending.iter().map(|(_, m, _)| *m);
    let mut found = (views.generic.into_iter().chain(pending)).filter(|&m| !cx.modules[m].is_std);
    if !cx.makes_unit() {
        at::note_fit(cx, VIEWS, found);
    } else if found.next().is_some() {
        at::refuse_packages(format_args!("one of them {VIEWS}"));
    }
}

/// Which types `Ctx::converted_in` looks for among a type's members.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Parts {
    Functions,
    /// Functions, and generators.
    Generators,
    Promises,
    /// Object types, with what they hold.
    Objects,
}

/// The function types of the program the conversion functions are made by.
struct FnTypes {
    /// Of the values the program widens (`crate::fn_hiding`).
    widened: std::rc::Rc<crate::fn_hiding::Widened>,
    /// Held as `any`, once a type needs them (`dynamic_same_fn`).
    held: Option<Vec<TyId>>,
}

/// Make the conversion function of every function type noted (module docs), and of those the
/// instantiations of generic targets give. Making one may note more (a result converted to an
/// object type holding functions).
fn make_fn_views(cx: &mut Ctx) {
    if let Some(module) = cx.fn_views.generic.take() {
        // Of a package's conversion, for the program that instantiates it: it is live there
        // whether or not its type is written anywhere ([`Ctx::library_fn_views`]).
        let module = match cx.modules[module].is_dependency() {
            true => cx.root,
            false => module,
        };
        let mut keep = |cx: &mut Ctx, t: TyId| {
            let own = cx.ty.core(t).unwrap_or(t);
            let fns = cx.fn_members(t);
            matches!(cx.ty.kind(own), TyKind::Param(_))
                || fns.into_iter().any(|f| cx.has_type_params(f))
        };
        for t in crate::any_iface_sites::instantiated_targets(cx, &mut keep) {
            cx.note_fn_views_in(t, module, Span::DUMMY);
            // What a type parameter is there.
            let own = cx.ty.core(t).unwrap_or(t);
            if matches!(cx.ty.kind(own), TyKind::FnPtr { .. }) {
                cx.note_fn_view(own, module, Span::DUMMY);
            }
        }
    }
    let widened = match cx.fn_views.pending.is_empty() {
        true => Default::default(),
        false => cx.widened_fns(),
    };
    let mut fns = FnTypes {
        widened: widened.into(),
        held: None,
    };
    while let Some((t, module, span)) = cx.fn_views.pending.pop() {
        velt_common::give_up::point();
        let made = make_view(cx, t, (module, span), &mut fns, false);
        cx.fn_views.made.insert(t, made);
    }
    let methods = (cx.fn_views.methods.iter()).filter(|(_, d)| d.is_none());
    let mut methods: Vec<TyId> = methods.map(|(t, _)| *t).collect();
    methods.sort_unstable_by_key(|t| t.0);
    for t in methods {
        velt_common::give_up::point();
        let made = make_view(cx, t, (cx.root, Span::DUMMY), &mut fns, true);
        cx.fn_views.methods.insert(t, made);
    }
}

/// The function `(f: any) => T` for the function or overload set type `t`: the closure calling
/// `f` through `any`, `method` with its first argument as `this`; for a generator type, the generator running the one `f` holds
/// (`dynamic_generator.rs`). `None` when there is no `any` or `t` has no such conversion (a
/// result of a promise type, which no `any` holds).
fn make_view(
    cx: &mut Ctx,
    t: TyId,
    (module, span): (usize, Span),
    fns: &mut FnTypes,
    method: bool,
) -> Option<DefId> {
    let defs = cx.any?;
    let any = cx.ty.intern(TyKind::Dyn(defs.any, vec![]));
    let params = match cx.ty.kind(t) {
        TyKind::FnPtr { params, .. } => Some(params.len()),
        _ if cx.is_overload_set(t) || cx.is_generic_fn(t) || cx.is_generator(t) => None,
        _ => return None,
    };
    if cx.is_generator(t) {
        // Every generator an `any` holds is one of the type as it is (velt_vir
        // `async_fn/gen_error.rs`).
        if !cx.holds_generator_of_others(t) {
            return None;
        }
        // The conversion calls its `next()` by name.
        cx.note_dyn_members(None);
    }
    let kind = match method {
        true => crate::hir::METHOD_VIEW,
        false => "<any as ",
    };
    let name = format!("{kind}{}>", cx.display(t));
    let mut info =
        crate::collect::fn_placeholder(name.clone(), span, span, module, FnKind::Free, None);
    info.params = vec![ParamSig {
        name: "f".to_string(),
        span,
        ty: any,
        mode: PassMode::Owned,
        default: None,
    }];
    info.ret = t;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    let def = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    let env = TyEnv::new(module, &[]);
    let mut g = FnCx::new(cx, module, env, Frame::new(FnKind::Free, Some(t)));
    // A value widened later passes every argument on.
    g.dyn_fn.widened = Some(fns.widened.clone());
    g.fn_name = name.clone();
    g.body_def = Some(def);
    g.cx.checking.push(def);
    let f = g.new_local("f", any, false, span, LocalKind::Param);
    let held = g.mk(H::Local(f, UseMode::Move), any, span);
    let value = match params {
        Some(n) if method => g.dynamic_as_method(held, t, n),
        Some(n) => match g.dynamic_as_fn(held, t, n) {
            Ok(v) => Some(v),
            Err(held) => {
                let from = fns.held.get_or_insert_with(|| g.cx.fns_held_as_any());
                g.dynamic_as_same_fn(held, t, n, from)
            }
        },
        None if g.cx.is_generator(t) => g.generator_from_any(held, t).ok(),
        None if g.cx.is_generic_fn(t) => g.dynamic_as_generic(held, t),
        None => g.dynamic_as_set(held, t),
    };
    let (value, made) = match value {
        Some(v) => (v, true),
        None => {
            // Never called (lowering keeps the exact check): a body all the same.
            let msg = g.str_lit(
                "ICE: an `any` converted to a function type it has none to",
                span,
            );
            let never = g.cx.ty.never;
            (
                g.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span),
                false,
            )
        }
    };
    g.cx.checking.pop();
    let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Free, None));
    drop(g);
    let fndef = hir::FnDef {
        name,
        generics: 0,
        params: vec![hir::Param {
            local: f,
            ty: any,
            mode: PassMode::Owned,
        }],
        ret: t,
        is_async: false,
        is_generator: false,
        self_ty: None,
        captures: vec![],
        shares_captures: false,
        let_go: vec![],
        body: hir::Body {
            locals: frame.locals,
            block: hir::Block {
                stmts: vec![hir::Stmt {
                    kind: hir::StmtKind::Return(Some(value)),
                    span,
                }],
                value: None,
                span,
            },
        },
        throws: None,
        span,
    };
    cx.defs[def.0 as usize] = Some(Def::Fn(fndef));
    let info = cx.fn_info_mut(def);
    info.local_kinds = frame.kinds;
    info.throw_srcs = frame.uncaught;
    made.then_some(def)
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    FnViews {
        made, own, pending, methods, generic, generators,
    }
}
