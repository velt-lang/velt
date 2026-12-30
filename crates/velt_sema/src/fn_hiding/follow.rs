//! What a widened function value may be (`super::check`, module docs "The widened value is
//! followed"): the closures and declared functions a local, a parameter or a call's result may
//! hold, and the values made where a function is hidden.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{DefId, Intrinsic, LocalId};

/// What a widened value may be (`values`).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Val {
    /// That closure or declared function.
    Fn(DefId),
    /// What the hides at that span make.
    At(Span),
    /// Any value of its type.
    Unknown,
}

/// The values local `l` of `d`'s body may hold (module docs). A `let` or `const` holds what the
/// body writes to it; a parameter also what its function's call sites pass (`calls`); a value
/// read from another local is what that one holds (`stack`: the locals being followed, a cycle
/// adding nothing). A local a closure captures may be written there, and isn't followed.
pub(super) fn values(
    cx: &Ctx,
    d: DefId,
    l: LocalId,
    calls: &Calls,
    stack: &mut Follow,
) -> Vec<Val> {
    struct Writes<'a, 'c> {
        cx: &'a Ctx<'c>,
        hidden: &'a rustc_hash::FxHashSet<Span>,
        l: LocalId,
        d: DefId,
        lets: usize,
        /// Written another way: a compound assignment, or bound by a pattern or a `catch`.
        other: bool,
        values: Vec<Arg>,
        /// The closures the body makes (a nested one reaches the local through one of them).
        closures: Vec<DefId>,
    }
    impl crate::visit_ref::Visit for Writes<'_, '_> {
        fn stmt(&mut self, s: &crate::hir::Stmt) {
            match &s.kind {
                crate::hir::StmtKind::Let { local, init } if *local == self.l => {
                    self.lets += 1;
                    if let Some(e) = init {
                        args_of(self.cx, e, Some(self.d), self.hidden, &mut self.values);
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
                E::Assign { place, value } if is_l(place) => {
                    args_of(self.cx, value, Some(self.d), self.hidden, &mut self.values)
                }
                E::CompoundAssign { place, .. } if is_l(place) => self.other = true,
                E::Closure(c) => self.closures.push(*c),
                _ => {}
            }
        }
    }
    if stack.on.contains(&(d, l)) {
        return vec![];
    }
    let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return vec![Val::Unknown];
    };
    if !stack.step() {
        return vec![Val::Unknown];
    }
    let mut w = Writes {
        cx,
        hidden: &calls.hidden,
        l,
        d,
        lets: 0,
        other: false,
        values: vec![],
        closures: vec![],
    };
    crate::visit_ref::block(&f.body.block, &mut w);
    if w.other {
        return vec![Val::Unknown];
    }
    // A closure's capture is the local of the body that makes the closure it reads; what this
    // body writes to it is a write there too (`written_in`).
    if let Some(x) = f.captures.iter().find(|x| x.inner == l) {
        return match calls.parent.get(&d) {
            Some(&p) => values(cx, p, x.outer, calls, stack),
            None => vec![Val::Unknown],
        };
    }
    // Declared by one `let`, or a parameter of a function every call of which names it: no
    // value, no method a call through a vtable or an interface may run (`Calls::methods`).
    match f.params.iter().position(|p| p.local == l) {
        None if w.lets == 1 => {}
        Some(i)
            if w.lets == 0
                && !calls.escaped.contains(&d)
                && (f.self_ty.is_none() || calls.methods.contains(&d)) =>
        {
            for call in calls.args.get(&d).into_iter().flatten() {
                match call.get(i) {
                    Some(a) => w.values.extend(a.iter().copied()),
                    None => w.values.push(Arg::Missing),
                }
            }
        }
        _ => return vec![Val::Unknown],
    }
    // A closure that captures the local may write it: then it isn't followed. One that only
    // reads it sees what this body writes.
    if w.closures.iter().any(|c| written_in(cx, *c, l, 0)) {
        return vec![Val::Unknown];
    }
    stack.on.push((d, l));
    let mut out: Vec<Val> = vec![];
    for a in w.values {
        for v in resolve(cx, a, calls, stack) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    stack.on.pop();
    out
}

/// Does closure `c` capture local `l` of the body that makes it and write it: assign it, bind
/// it by a pattern or a `catch`, or capture it in a closure of its own that does?
fn written_in(cx: &Ctx, c: DefId, l: LocalId, depth: usize) -> bool {
    struct Writes {
        l: LocalId,
        written: bool,
        closures: Vec<DefId>,
    }
    impl crate::visit_ref::Visit for Writes {
        fn stmt(&mut self, s: &crate::hir::Stmt) {
            if let crate::hir::StmtKind::Try {
                catch: Some((Some(c), _)),
                ..
            } = &s.kind
            {
                self.written |= *c == self.l;
            }
        }
        fn pat(&mut self, p: &crate::hir::Pat) {
            use crate::hir::PatKind as P;
            if let P::Binding(x, _) | P::Array { rest: Some(x), .. } = &p.kind {
                self.written |= *x == self.l;
            }
        }
        fn expr(&mut self, e: &crate::hir::Expr) {
            use crate::hir::ExprKind as E;
            let l = self.l;
            match &e.kind {
                E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                    self.written |= matches!(place.kind, E::Local(x, _) if x == l);
                }
                E::Closure(c) => self.closures.push(*c),
                _ => {}
            }
        }
    }
    let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(c.0 as usize) else {
        return false;
    };
    let Some(x) = f.captures.iter().find(|x| x.outer == l) else {
        return false;
    };
    if depth >= MAX_FOLLOWED {
        return true;
    }
    let mut w = Writes {
        l: x.inner,
        written: false,
        closures: vec![],
    };
    crate::visit_ref::block(&f.body.block, &mut w);
    w.written || (w.closures.iter()).any(|n| written_in(cx, *n, x.inner, depth + 1))
}

/// What `values` follows for one widening.
#[derive(Default)]
pub(super) struct Follow {
    /// The locals (and the functions' returns, `returns`) being followed: one met again adds
    /// nothing to what is being found.
    on: Vec<(DefId, LocalId)>,
    /// The locals and returns followed so far.
    work: usize,
}

impl Follow {
    /// Follow one more: false once they are too deep or too many (the value then counts as any).
    fn step(&mut self) -> bool {
        self.work += 1;
        self.on.len() < MAX_FOLLOWED && self.work <= MAX_WORK
    }
}

/// Locals `values` follows through one another before a value counts as any.
const MAX_FOLLOWED: usize = 16;

/// Locals and returns `values` follows for one widening before a value counts as any.
const MAX_WORK: usize = 256;

/// What value `a` may be: a value where a function is hidden is what the hides there make (a
/// wrapper, or that function as a type listing fewer parameters), though it names a function.
pub(super) fn resolve(cx: &Ctx, a: Arg, calls: &Calls, stack: &mut Follow) -> Vec<Val> {
    match a {
        Arg::Fn(_, s) | Arg::Local(_, _, s) | Arg::Ret(_, s) | Arg::Other(s)
            if calls.hidden.contains(&s) =>
        {
            vec![Val::At(s)]
        }
        Arg::Fn(d, _) => closure_vals(cx, d, calls),
        Arg::Local(b, l, _) => values(cx, b, l, calls, stack),
        Arg::Ret(g, _) => returns(cx, g, calls, stack),
        Arg::Other(_) | Arg::Missing => vec![Val::Unknown],
    }
}

/// The values function `g` may return: what its `return`s and its body's value are.
fn returns(cx: &Ctx, g: DefId, calls: &Calls, stack: &mut Follow) -> Vec<Val> {
    struct Returns<'a, 'c> {
        cx: &'a Ctx<'c>,
        hidden: &'a rustc_hash::FxHashSet<Span>,
        g: DefId,
        values: Vec<Arg>,
    }
    impl crate::visit_ref::Visit for Returns<'_, '_> {
        fn stmt(&mut self, s: &crate::hir::Stmt) {
            if let crate::hir::StmtKind::Return(Some(e)) = &s.kind {
                args_of(self.cx, e, Some(self.g), self.hidden, &mut self.values);
            }
        }
    }
    // The body's own `return`s: no local of it is this one.
    let key = (g, LocalId(u32::MAX));
    if stack.on.contains(&key) {
        return vec![];
    }
    let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
        return vec![Val::Unknown];
    };
    if f.is_async || f.is_generator || !stack.step() {
        return vec![Val::Unknown];
    }
    let mut r = Returns {
        cx,
        hidden: &calls.hidden,
        g,
        values: vec![],
    };
    crate::visit_ref::block(&f.body.block, &mut r);
    if let Some(v) = &f.body.block.value {
        args_of(cx, v, Some(g), &calls.hidden, &mut r.values);
    }
    stack.on.push(key);
    let mut out: Vec<Val> = vec![];
    for a in r.values {
        for v in resolve(cx, a, calls, stack) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    stack.on.pop();
    out
}

/// What closure or declared function `c` is: itself, and when it is made where a function is
/// hidden (a wrapper, a rest arrow as a type listing fewer parameters, a parameter's default
/// filled in at a call) what the hides there make.
pub(super) fn closure_vals(cx: &Ctx, c: DefId, calls: &Calls) -> Vec<Val> {
    match cx.defs.get(c.0 as usize) {
        Some(Some(crate::hir::Def::Fn(f))) if calls.hidden.contains(&f.span) => {
            vec![Val::Fn(c), Val::At(f.span)]
        }
        _ => vec![Val::Fn(c)],
    }
}

/// A value as written, where `values` follows it.
#[derive(Clone, Copy)]
pub(super) enum Arg {
    /// A closure or declared function.
    Fn(DefId, Span),
    /// A local of body `.0`.
    Local(DefId, LocalId, Span),
    /// A call of function `.0` naming it: what it returns.
    Ret(DefId, Span),
    /// Another expression.
    Other(Span),
    /// No argument.
    Missing,
}

/// The values expression `e` of body `d` may be, as written, into `out`: a literal holds no
/// function; a conditional holds what its branches do, a `match` what its arms do (an
/// optional's payload what the optional holds), a block its value, a share or a copy what it
/// copies (a closure's capture read by value). So a parameter's default
/// the function applies itself (`cb ?? default`, a passed `null` for it) is followed.
fn args_of(
    cx: &Ctx,
    e: &crate::hir::Expr,
    d: Option<DefId>,
    hidden: &rustc_hash::FxHashSet<Span>,
    out: &mut Vec<Arg>,
) {
    use crate::hir::{ExprKind as E, PatKind as P};
    if hidden.contains(&e.span) {
        out.push(Arg::Other(e.span));
        return;
    }
    match (&e.kind, d) {
        (E::Closure(f) | E::FnRef(f, _), _) => out.push(Arg::Fn(*f, e.span)),
        (E::Local(l, _), Some(d)) => out.push(Arg::Local(d, *l, e.span)),
        (E::Lit(_), _) => {}
        (
            E::Call {
                callee: crate::hir::Callee::Def(g, _),
                ..
            },
            _,
        ) => out.push(Arg::Ret(*g, e.span)),
        // Another reference to the value, or a copy of it: the same function.
        (
            E::Call {
                callee: crate::hir::Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone),
                args,
            },
            _,
        ) if args.len() == 1 => args_of(cx, &args[0], d, hidden, out),
        // A value tested, or a parameter its default was not needed for.
        (E::WrapSome(x) | E::UnwrapSome(x, _), _) => args_of(cx, x, d, hidden, out),
        (E::If { then, els, .. }, _) => {
            args_of(cx, then, d, hidden, out);
            args_of(cx, els, d, hidden, out);
        }
        (E::Block(b), _) => match &b.value {
            Some(v) => args_of(cx, v, d, hidden, out),
            None => out.push(Arg::Other(e.span)),
        },
        (E::Match { scrutinee, arms }, _) => {
            for a in arms.iter().filter(|a| a.body.ty != cx.ty.never) {
                let payload = match (&a.pat.kind, &a.body.kind) {
                    (P::Some(p), E::Local(x, _)) => {
                        matches!(p.kind, P::Binding(y, _) if y == *x)
                    }
                    _ => false,
                };
                match (payload, a.guard.is_none()) {
                    (true, true) => args_of(cx, scrutinee, d, hidden, out),
                    _ => args_of(cx, &a.body, d, hidden, out),
                }
            }
        }
        _ => out.push(Arg::Other(e.span)),
    }
}

/// The calls of every declared function, for the parameters `values` follows.
pub(super) struct Calls {
    /// Per function called by name, each call's arguments, each as the values it may be
    /// (`args_of`).
    args: rustc_hash::FxHashMap<DefId, Vec<Vec<Vec<Arg>>>>,
    /// The functions used as values (called through them, by what they are passed to).
    escaped: rustc_hash::FxHashSet<DefId>,
    /// Per closure, the body that makes it (whose locals its captures read).
    parent: rustc_hash::FxHashMap<DefId, DefId>,
    /// The methods only a call naming them runs: in no vtable (nothing overrides them), named
    /// as no interface's method (no interface call reaches them).
    methods: rustc_hash::FxHashSet<DefId>,
    /// Per argument of a call naming its function that may be a function, by the argument's span:
    /// the function and the parameter it is passed to.
    at: rustc_hash::FxHashMap<Span, (DefId, usize)>,
    /// The spans of the hides: a value there is not the function it names.
    hidden: rustc_hash::FxHashSet<Span>,
}

impl Calls {
    pub(super) fn of(cx: &Ctx, hidden: rustc_hash::FxHashSet<Span>) -> Calls {
        use crate::hir::{Callee, ExprKind as E};
        let mut c = Calls {
            args: Default::default(),
            escaped: Default::default(),
            parent: Default::default(),
            methods: methods_named_only(cx),
            at: Default::default(),
            hidden: hidden.clone(),
        };
        let mut see = |e: &crate::hir::Expr, body: Option<DefId>| match &e.kind {
            E::Call {
                callee: Callee::Def(g, _),
                args,
                ..
            } => {
                // A parameter's default filled in at the call is a closure made at the
                // parameter (`closure_vals`).
                let a = (args.iter())
                    .map(|a| {
                        let mut out = vec![];
                        args_of(cx, a, body, &hidden, &mut out);
                        out
                    })
                    .collect();
                c.args.entry(*g).or_default().push(a);
                // The outermost call at a span: what sema makes around an argument (a call
                // converting it) has the argument's span, and is visited after.
                // One that is no function isn't what is hidden there (a method value's receiver,
                // passed to the method at the method value's span).
                for (i, a) in (args.iter().enumerate()).filter(|(_, a)| !no_fn(cx, a.ty)) {
                    c.at.entry(a.span).or_insert((*g, i));
                }
            }
            // A function value, and a closure, which is called through its value.
            E::FnRef(g, _) => {
                c.escaped.insert(*g);
            }
            E::Closure(g) => {
                c.escaped.insert(*g);
                if let Some(b) = body {
                    c.parent.insert(*g, b);
                }
            }
            _ => {}
        };
        // Of the unit's functions those the program has, as a whole check: to look at the others would read
        // each of them from it.
        for i in 0..cx.defs.len() {
            let d = DefId(i as u32);
            if !crate::body::lazy_std::walks(cx, d) {
                continue;
            }
            if let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(i) {
                let body = Some(d);
                crate::visit_ref::exprs(&f.body.block, &mut |e| see(e, body));
            }
        }
        // Field defaults and module variables' initializers call functions too.
        let walks = |d: DefId| crate::body::lazy_std::walks(cx, d);
        let see = &mut |_: &crate::types::Types, _: DefId, e: &crate::hir::Expr| see(e, None);
        crate::inst_sites::for_each_init_of(&cx.ty, &cx.info, true, &walks, see);
        c
    }
}

/// Is a value of type `t` no function, whatever it holds: a class instance or a primitive?
fn no_fn(cx: &Ctx, t: crate::hir::TyId) -> bool {
    use crate::hir::TyKind as T;
    match cx.ty.kind(t) {
        T::Adt(d, _) => cx.adt(*d).is_some() && !cx.is_callable_object(t),
        T::Option(x, _) => no_fn(cx, *x),
        T::Int(_) | T::Float(_) | T::Bool | T::Str | T::Array(_) => true,
        _ => false,
    }
}

/// The class methods only calls naming them run (`Calls::methods`).
fn methods_named_only(cx: &Ctx) -> rustc_hash::FxHashSet<DefId> {
    use crate::units::kind;
    let all =
        |kind| (crate::body::lazy_std::defs_of(cx, kind).into_iter()).map(|i| DefId(i as u32));
    let iface: rustc_hash::FxHashSet<&str> = all(kind::IFACE)
        .filter_map(|d| cx.iface(d))
        .flat_map(|i| i.methods.iter().map(|m| m.name.as_str()))
        .collect();
    let virt: rustc_hash::FxHashSet<DefId> = all(kind::ADT)
        .filter_map(|d| cx.vtable_of(d))
        .flat_map(|v| v.iter().copied())
        .collect();
    all(kind::ADT)
        .filter_map(|d| cx.adt(d))
        .flat_map(|a| a.methods.iter())
        .filter(|(k, m)| !m.is_static && !virt.contains(&m.def) && !iface.contains(k.as_str()))
        .map(|(_, m)| m.def)
        .collect()
}

/// Does the hide at `span` stay where it is made (module docs): is it an argument of a call
/// naming its function, whose parameter that function's body only calls (no closure
/// captures it, nothing else reads it)? Then no widening reaches the function hidden there.
pub(super) fn stays(cx: &Ctx, span: Span, calls: &Calls) -> bool {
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
