//! Function values whose type lists fewer parameters than the function takes (#3038).
//!
//! TypeScript lets a function taking more parameters, optional or with defaults or a rest one,
//! be a value of a type listing fewer (`const f: () => number = (x?: number) => …`), and a
//! value of a type taking fewer parameters be one of a type taking more (`const g: (x: number)
//! => number = f`). Node passes `g(5)`'s argument on to the function itself. Velt calls a
//! function through its type: `f` is a wrapper or closure taking none, so `g`'s wrapper, which
//! passes the first parameters `f`'s type lists, would drop the `5` (`fn_widen`).
//!
//! So checking a body records both conversions, and this pass refuses a widening of a value
//! whose type a function was **hidden** into: one made from a function taking parameters the
//! type doesn't list.
//! - **Hidden**: an arrow whose defaulted parameters go past the expected type's (`closure`), a
//!   function value adapted to a type passing fewer arguments than it takes, a rest parameter
//!   among them (`callback_adapter`, `widened_params`' rest shapes, method values, generic
//!   functions), and a conversion of a dynamic value to a function type. A dynamic value holds
//!   a function the program converted to a dynamic type, so such a conversion to `T` hides
//!   parameters only when the program converts to one a function that may be a `T` taking
//!   more (`boxed_fns`).
//! - **Widened**: a function value converted to a type taking more parameters
//!   (`widened_params`, a field of an object copy, a callback passed more arguments).
//!
//! A widening that adds only `void` parameters passes `undefined` for them, which a hidden
//! optional parameter or one with a default can't tell from no argument: it matches only a hide
//! that may leave out a rest parameter (whose array would be one longer in Node).
//!
//! Types are matched by their parameter and result types, error sets left out. A hide in a
//! generic body whose type mentions its type parameters is one at each type its instantiations
//! make (`instances`); a type that still mentions one (a widening in a generic body, or a hide
//! whose instantiations can't all be followed) matches any of its arity.
//!
//! A widened value known to be one closure (an arrow or a declared function) takes the
//! parameters its type lists unless that closure is one hidden into its type: it is no other
//! function, whatever else the program makes of its type. So does a local every value of which
//! is an arrow or a declared function (`local_values`): a `let`'s or `const`'s writes, and a
//! parameter's arguments at the call sites of its function when the function is no value and no
//! method (calls name it, so they are all of them). A value where a function is hidden is none
//! of these, though it names one: it is a wrapper, or the function as a type listing fewer
//! parameters.
//!
//! A trailing parameter of type `void` left out (`resolve` of a `Promise<void>` as a `() => void`)
//! is no hidden one: it holds nothing Velt keeps, whatever it is passed.
//!
//! A hide that stays where it is made matches no widening (`stays`): a function passed to a
//! parameter of a function called by name, whose body only calls that parameter (`run(tick)`
//! with `function run(f: () => void) { f(); }`). The hidden function goes nowhere else.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{DefId, LocalId, TyId, TyKind};

mod instances;

/// What checking the bodies found (module docs), in order (`Ctx::fn_hiding`).
#[derive(Clone, Copy)]
pub(crate) enum Event {
    /// A value of function type `ty` made from a function taking parameters it doesn't list:
    /// `closure`, when it is one closure (an arrow whose defaulted parameters it leaves out).
    Hide {
        ty: TyId,
        span: Span,
        closure: Option<DefId>,
        dynamic: bool,
        /// The function may take a rest parameter.
        rest: bool,
        /// The body it is in (`Ctx::checking`), whose instantiations its type is made at when
        /// it mentions type parameters (`instances`).
        within: Option<DefId>,
    },
    /// A value of function type `from` converted to `to`, which takes more parameters, with
    /// what the value is known to be (module docs).
    Widen {
        from: TyId,
        to: TyId,
        span: Span,
        exact: Origin,
    },
}

/// What a widened function value is known to be (`Event::Widen`).
#[derive(Clone, Copy)]
pub(crate) enum Origin {
    Unknown,
    /// That closure or declared function.
    Closure(DefId),
    /// The value of a local of the body of `.0` (not a closure's): what the body writes to it
    /// (`local_values`).
    Local(DefId, LocalId),
}

impl Ctx<'_> {
    /// A function hidden into function type `ty` at `span` (module docs).
    /// `rest`: the function may take a rest parameter.
    pub(crate) fn note_hide(&mut self, ty: TyId, span: Span, rest: bool) {
        self.note_hidden(ty, span, None, rest);
    }

    /// A function hidden into function type `ty` at `span`, the value `closure` when it is one.
    pub(crate) fn note_hidden(&mut self, ty: TyId, span: Span, closure: Option<DefId>, rest: bool) {
        if arity(self, ty).is_some() {
            (self.fn_hiding).push(Event::Hide {
                ty,
                span,
                closure,
                dynamic: false,
                rest,
                within: self.checking.last().copied(),
            });
        }
    }

    /// A dynamic value converted to function type `ty` at `span` (module docs).
    pub(crate) fn note_dynamic_fn(&mut self, ty: TyId, span: Span) {
        if arity(self, ty).is_some() {
            (self.fn_hiding).push(Event::Hide {
                ty,
                span,
                closure: None,
                dynamic: true,
                rest: true,
                within: self.checking.last().copied(),
            });
        }
    }

    /// A value of function type `from` widened to `to`, taking more parameters, at `span`:
    /// `exact`, what it is known to be.
    pub(crate) fn note_fn_widen(&mut self, from: TyId, to: TyId, span: Span, exact: Origin) {
        if fixed_params(self, from).is_some_and(|f| fixed_params(self, to).is_some_and(|t| f < t)) {
            (self.fn_hiding).push(Event::Widen {
                from,
                to,
                span,
                exact,
            });
        }
    }
}

/// The parameter count of function type `t` (a generic function's too, `crate::generic_fns`)
/// and whether its last one is a rest one; `None` for any other type.
fn arity(cx: &Ctx, t: TyId) -> Option<(usize, bool)> {
    match cx.ty.kind(t) {
        TyKind::FnPtr { params, rest, .. } => Some((params.len(), *rest)),
        _ => cx.generic_sig(t).map(|g| (g.method.params.len(), false)),
    }
}

/// The number of fixed parameters of function type `t`, or `None` when it has a rest one (a
/// value of it takes every argument) or is no function type.
fn fixed_params(cx: &Ctx, t: TyId) -> Option<usize> {
    arity(cx, t).filter(|(_, rest)| !rest).map(|(n, _)| n)
}

/// Report the widenings of a type a function was hidden into.
pub(crate) fn check(cx: &mut Ctx) {
    let events = std::mem::take(&mut cx.fn_hiding);
    let hides: Vec<Hidden> = (events.iter())
        .filter_map(|e| match *e {
            Event::Hide {
                ty,
                span,
                closure,
                dynamic,
                rest,
                within,
            } => Some(Hidden {
                ty,
                span,
                closure,
                dynamic,
                rest,
                within,
            }),
            Event::Widen { .. } => None,
        })
        .collect();
    let mut boxed: Option<Vec<TyId>> = None;
    let mut insts: Option<Vec<Option<Vec<TyId>>>> = None;
    if hides.is_empty() || !events.iter().any(|e| matches!(e, Event::Widen { .. })) {
        return;
    }
    let calls = Calls::of(cx, hides.iter().map(|h| h.span).collect());
    let hides: Vec<Hidden> = (hides.into_iter())
        .filter(|h| h.dynamic || !stays(cx, h.span, &calls))
        .collect();
    if hides.is_empty() {
        return;
    }
    let mut reported = rustc_hash::FxHashSet::default();
    for e in &events {
        let Event::Widen {
            from,
            to,
            span,
            exact,
        } = *e
        else {
            continue;
        };
        if !reported.insert(span) {
            continue;
        }
        let void_only = adds_only_void(cx, from, to);
        let closures = match exact {
            // A closure made where a function is hidden (a wrapper, a rest arrow as a type
            // listing fewer parameters) is no known one.
            Origin::Closure(c) => match cx.defs.get(c.0 as usize) {
                Some(Some(crate::hir::Def::Fn(f))) if calls.hidden.contains(&f.span) => None,
                _ => Some(vec![c]),
            },
            Origin::Local(d, l) => local_values(cx, d, l, &calls),
            Origin::Unknown => None,
        };
        let found = match closures {
            Some(cs) => (hides.iter())
                .find(|h| h.closure.is_some_and(|c| cs.contains(&c)) && (h.rest || !void_only)),
            None => hides.iter().enumerate().find_map(|(k, h)| {
                if !(h.rest || !void_only) || !may_be_same(cx, h.ty, from, 0) {
                    return None;
                }
                // A hide in a generic body: the types its instantiations make (`instances`).
                let tys = match instances::has_param(cx, h.ty) {
                    true => {
                        let items: Vec<_> = hides.iter().map(|h| (h.ty, h.within)).collect();
                        insts.get_or_insert_with(|| instances::of(cx, &items))[k].clone()
                    }
                    false => None,
                };
                let tys = tys.unwrap_or_else(|| vec![h.ty]);
                tys.into_iter()
                    .any(|t| {
                        may_be_same(cx, t, from, 0)
                            && (!h.dynamic || {
                                let fns = boxed.get_or_insert_with(|| boxed_fns(cx));
                                (fns.clone().into_iter()).any(|f| may_hide(cx, f, t, void_only))
                            })
                    })
                    .then_some(h)
            }),
        };
        if let Some(h) = found {
            report(cx, from, to, span, (h.ty, h.span));
        }
    }
}

/// The closures and declared functions local `l` of `d`'s body may hold (module docs): `None`
/// unless every value it may hold is one. A `let` or `const` holds what the body writes to it; a
/// parameter also what its function's call sites pass (`calls`, filled on first use); a local a
/// closure captures may be written there, and isn't followed.
fn local_values(cx: &Ctx, d: DefId, l: LocalId, calls: &Calls) -> Option<Vec<DefId>> {
    struct Writes {
        l: LocalId,
        lets: usize,
        /// Written another way: a compound assignment, or bound by a pattern or a `catch`.
        other: bool,
        values: Vec<Option<(DefId, Span)>>,
        /// The closures the body makes (a nested one reaches the local through one of them).
        closures: Vec<DefId>,
    }
    fn exact(e: &crate::hir::Expr) -> Option<(DefId, Span)> {
        exact_fn_value(e).map(|d| (d, e.span))
    }
    impl crate::visit_ref::Visit for Writes {
        fn stmt(&mut self, s: &crate::hir::Stmt) {
            match &s.kind {
                crate::hir::StmtKind::Let { local, init } if *local == self.l => {
                    self.lets += 1;
                    if let Some(e) = init {
                        self.values.push(exact(e));
                    }
                }
                crate::hir::StmtKind::Try {
                    catch: Some((Some(c), _)),
                    ..
                } if *c == self.l => self.other = true,
                _ => {}
            }
        }
        fn pat(&mut self, p: &crate::hir::Pat) {
            use crate::hir::PatKind as P;
            match &p.kind {
                P::Binding(x, _) | P::Array { rest: Some(x), .. } if *x == self.l => {
                    self.other = true
                }
                _ => {}
            }
        }
        fn expr(&mut self, e: &crate::hir::Expr) {
            use crate::hir::ExprKind as E;
            let l = self.l;
            let is_l = |p: &crate::hir::Expr| matches!(p.kind, E::Local(x, _) if x == l);
            match &e.kind {
                E::Assign { place, value } if is_l(place) => self.values.push(exact(value)),
                E::CompoundAssign { place, .. } if is_l(place) => self.other = true,
                E::Closure(c) => self.closures.push(*c),
                _ => {}
            }
        }
    }
    let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return None;
    };
    let mut w = Writes {
        l,
        lets: 0,
        other: false,
        values: vec![],
        closures: vec![],
    };
    crate::visit_ref::block(&f.body.block, &mut w);
    if w.other {
        return None;
    }
    // Declared by one `let`, or a parameter of a function that is no method (a call through a
    // vtable or an interface names no definition).
    match f.params.iter().position(|p| p.local == l) {
        None if w.lets == 1 => {}
        Some(i) if w.lets == 0 && f.self_ty.is_none() => {
            if calls.escaped.contains(&d) {
                return None;
            }
            let args = calls.args.get(&d).into_iter().flatten();
            w.values.extend(args.map(|a| a.get(i).copied().flatten()));
        }
        _ => return None,
    }
    let captured = w.closures.iter().any(|c| {
        matches!(cx.defs.get(c.0 as usize), Some(Some(crate::hir::Def::Fn(c))) if c.captures.iter().any(|x| x.outer == l))
    });
    if captured {
        return None;
    }
    // A value a function is hidden at is a wrapper, or that function as another type: no
    // value known.
    let known = |v: Option<(DefId, Span)>| v.filter(|(_, s)| !calls.hidden.contains(s));
    w.values
        .into_iter()
        .map(|v| known(v).map(|(d, _)| d))
        .collect()
}

/// One call's arguments: the closure or declared function each one is, if it is one, and where.
type CallArgs = Vec<Option<(DefId, Span)>>;

/// The calls of every declared function, for the parameters `local_values` follows.
struct Calls {
    /// Per function called by name, each call's arguments: the closure or declared function
    /// each one is, if it is one, and where.
    args: rustc_hash::FxHashMap<DefId, Vec<CallArgs>>,
    /// The functions used as values (called through them, by what they are passed to).
    escaped: rustc_hash::FxHashSet<DefId>,
    /// Per argument of a call naming its function, by the argument's span: the function and
    /// the parameter it is passed to.
    at: rustc_hash::FxHashMap<Span, (DefId, usize)>,
    /// The spans of the hides: a value there is not the function it names.
    hidden: rustc_hash::FxHashSet<Span>,
}

impl Calls {
    fn of(cx: &Ctx, hidden: rustc_hash::FxHashSet<Span>) -> Calls {
        use crate::hir::{Callee, ExprKind as E};
        let mut c = Calls {
            args: Default::default(),
            escaped: Default::default(),
            at: Default::default(),
            hidden,
        };
        let mut see = |e: &crate::hir::Expr| match &e.kind {
            E::Call {
                callee: Callee::Def(g, _),
                args,
                ..
            } => {
                let a = (args.iter())
                    .map(|a| exact_fn_value(a).map(|d| (d, a.span)))
                    .collect();
                c.args.entry(*g).or_default().push(a);
                // The outermost call at a span: what sema makes around an argument (a call
                // converting it) has the argument's span, and is visited after.
                for (i, a) in args.iter().enumerate() {
                    c.at.entry(a.span).or_insert((*g, i));
                }
            }
            // A function value, and a closure, which is called through its value.
            E::FnRef(g, _) | E::Closure(g) => {
                c.escaped.insert(*g);
            }
            _ => {}
        };
        for d in cx.defs.iter().flatten() {
            if let crate::hir::Def::Fn(f) = d {
                crate::visit_ref::exprs(&f.body.block, &mut see);
            }
        }
        // Field defaults and module variables' initializers call functions too.
        crate::inst_sites::for_each_init(&cx.ty, &cx.info, true, &mut |_, _, e| see(e));
        c
    }
}

/// Does the hide at `span` stay where it is made (module docs): is it an argument of a call
/// naming its function, whose parameter that function's body only calls (no closure
/// captures it, nothing else reads it)? Then no widening reaches the function hidden there.
fn stays(cx: &Ctx, span: Span, calls: &Calls) -> bool {
    struct Uses {
        l: LocalId,
        reads: usize,
        calls: usize,
        closures: Vec<DefId>,
    }
    impl crate::visit_ref::Visit for Uses {
        fn local(&mut self, l: LocalId) {
            self.reads += usize::from(l == self.l);
        }
        fn expr(&mut self, e: &crate::hir::Expr) {
            use crate::hir::{Callee, ExprKind as E};
            match &e.kind {
                E::Call {
                    callee: Callee::Indirect(f),
                    ..
                } if matches!(f.kind, E::Local(x, _) if x == self.l) => self.calls += 1,
                E::Closure(c) => self.closures.push(*c),
                _ => {}
            }
        }
    }
    let Some(&(g, i)) = calls.at.get(&span) else {
        return false;
    };
    let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
        return false;
    };
    let Some(p) = f.params.get(i) else {
        return false;
    };
    let mut u = Uses {
        l: p.local,
        reads: 0,
        calls: 0,
        closures: vec![],
    };
    crate::visit_ref::block(&f.body.block, &mut u);
    let captured = u.closures.iter().any(|c| {
        matches!(cx.defs.get(c.0 as usize), Some(Some(crate::hir::Def::Fn(c))) if c.captures.iter().any(|x| x.outer == p.local))
    });
    !captured && u.reads == u.calls
}

/// The closure or declared function `e` is, if it is one (not a wrapper of one).
fn exact_fn_value(e: &crate::hir::Expr) -> Option<DefId> {
    match &e.kind {
        crate::hir::ExprKind::Closure(d) | crate::hir::ExprKind::FnRef(d, _) => Some(*d),
        _ => None,
    }
}

/// A hide (`Event::Hide`) as the pass reads it.
struct Hidden {
    ty: TyId,
    span: Span,
    closure: Option<DefId>,
    dynamic: bool,
    rest: bool,
    within: Option<DefId>,
}

/// Are the parameters `to` adds to `from`'s all `void` (or `undefined`): a call passes
/// `undefined` for each?
fn adds_only_void(cx: &Ctx, from: TyId, to: TyId) -> bool {
    let (TyKind::FnPtr { params: f, .. }, TyKind::FnPtr { params: t, .. }) =
        (cx.ty.kind(from), cx.ty.kind(to))
    else {
        return false;
    };
    let undefined = |p: TyId| {
        matches!(cx.ty.kind(p), TyKind::Unit)
            || (cx.ty.nothing_of(p).is_some_and(|n| n.has_undefined())
                && cx.ty.opt_payload(p).is_none())
    };
    t.iter().skip(f.len()).all(|p| undefined(*p))
}

/// The function types of the values the program converts to a dynamic type (`ToDyn`), std's
/// included: one in a generic body at each type its instantiations make (`instances`).
fn boxed_fns(cx: &mut Ctx) -> Vec<TyId> {
    let mut found = rustc_hash::FxHashSet::default();
    for (i, d) in cx.defs.iter().enumerate() {
        let Some(crate::hir::Def::Fn(f)) = d else {
            continue;
        };
        crate::visit_ref::exprs(&f.body.block, &mut |e: &crate::hir::Expr| {
            if let crate::hir::ExprKind::ToDyn { expr, .. } = &e.kind {
                if arity(cx, expr.ty).is_some() {
                    found.insert((expr.ty, Some(DefId(i as u32))));
                }
            }
        });
    }
    let items: Vec<(TyId, Option<DefId>)> = found.into_iter().collect();
    let open = items.iter().any(|(t, _)| instances::has_param(cx, *t));
    let insts = match open {
        true => instances::of(cx, &items),
        false => vec![None; items.len()],
    };
    let mut out = rustc_hash::FxHashSet::default();
    for ((t, _), i) in items.into_iter().zip(insts) {
        match i {
            Some(ts) if instances::has_param(cx, t) => out.extend(ts),
            _ => {
                out.insert(t);
            }
        }
    }
    out.into_iter().collect()
}

/// May a function of type `f` be a `t` taking more parameters: a rest one or more of them, the
/// first ones and the result possibly `t`'s? `rest_only`: a rest one (`adds_only_void`).
fn may_hide(cx: &mut Ctx, f: TyId, t: TyId, rest_only: bool) -> bool {
    let (Some((nf, rf)), Some((nt, rt))) = (arity(cx, f), arity(cx, t)) else {
        return false;
    };
    if rt || (!rf && (rest_only || nf <= nt)) {
        return false;
    }
    match (cx.ty.kind(f).clone(), cx.ty.kind(t).clone()) {
        (
            TyKind::FnPtr {
                params: pf,
                ret: ff,
                ..
            },
            TyKind::FnPtr {
                params: pt,
                ret: ft,
                ..
            },
        ) => {
            pt.iter().zip(&pf).all(|(a, b)| may_be_same(cx, *a, *b, 1))
                && may_be_same(cx, ff, ft, 1)
        }
        // A generic function: any of its instantiations.
        _ => true,
    }
}

/// May function types `a` and `b` be one type: the same parameter and result types, error sets
/// left out, a type parameter standing for any type (module docs)?
fn may_be_same(cx: &mut Ctx, a: TyId, b: TyId, depth: u32) -> bool {
    if a == b || depth > 8 || cx.canon(a) == cx.canon(b) {
        return true;
    }
    match (cx.ty.kind(a).clone(), cx.ty.kind(b).clone()) {
        // A type parameter (or a type made of one) inside a function type stands for any type;
        // two function types still need the same parameter count to be one.
        (TyKind::Param(_) | TyKind::Op(..), _) | (_, TyKind::Param(_) | TyKind::Op(..)) => true,
        (
            TyKind::FnPtr {
                params: pa,
                ret: ra,
                rest: xa,
                ..
            },
            TyKind::FnPtr {
                params: pb,
                ret: rb,
                rest: xb,
                ..
            },
        ) => {
            pa.len() == pb.len()
                && xa == xb
                && pa
                    .iter()
                    .zip(&pb)
                    .all(|(p, q)| may_be_same(cx, *p, *q, depth + 1))
                && may_be_same(cx, ra, rb, depth + 1)
        }
        // A generic function type stands for every instantiation: one of the same arity may be
        // one of them.
        _ if cx.generic_sig(a).is_some() || cx.generic_sig(b).is_some() => {
            arity(cx, a).is_some() && arity(cx, a) == arity(cx, b)
        }
        // Other types mentioning a type parameter (`T[]`, `Promise<T>`) may be any of theirs.
        _ => depth > 0 && (open(cx, a) || open(cx, b)),
    }
}

/// Does `t` mention a type parameter (or a type computed from one)?
fn open(cx: &Ctx, t: TyId) -> bool {
    let mut found = false;
    cx.ty.visit(t, &mut |k| {
        found |= matches!(k, TyKind::Param(_) | TyKind::Op(..))
    });
    found
}

/// Function type `t` as the message shows it: an error set checking hasn't settled (a
/// callback's expected type, filled in from the call) is left out, as a type written without
/// `throws` shows.
fn shown(cx: &mut Ctx, t: TyId) -> String {
    let error = cx.ty.error;
    let never = cx.ty.never;
    let plain = match cx.ty.kind(t).clone() {
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } if throws == error => cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest,
        }),
        _ => t,
    };
    cx.display(plain)
}

fn report(cx: &mut Ctx, from: TyId, to: TyId, span: Span, (hidden, at): (TyId, Span)) {
    // A callback's result checking hasn't settled (`map`'s `U`) is the function's own.
    let to = match (cx.ty.kind(to).clone(), cx.ty.kind(from)) {
        (
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            },
            TyKind::FnPtr { ret: own, .. },
        ) if ret == cx.ty.error => {
            let ret = *own;
            cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            })
        }
        _ => to,
    };
    let (f, t, h) = (shown(cx, from), shown(cx, to), shown(cx, hidden));
    let d = Diagnostic::error(
        format!(
            "a `{f}` converts to `{t}` by passing it only the first arguments, and this program makes a `{f}` from a function taking parameters `{f}` doesn't list"
        ),
        span,
    )
    .with_label(
        at,
        format!("a function taking more parameters becomes a `{h}` here"),
    )
    .with_note(format!(
        "TypeScript allows both and Node passes a call's arguments on to the function itself; Velt calls a `{f}` with the arguments its type lists, so the function made one here would not get the ones a `{t}` call adds"
    ))
    .with_note(format!(
        "declare the parameters the function reads in `{f}` (optional ones as `x?: T`), or convert the function itself to `{t}`"
    ));
    cx.error(d);
}
