//! `one({ a: 2, b: "x" })` of a `one<A, B>(o: { a: A; b: B }): A | B` where a `string | number` is
//! expected (#7040). The type parameters get the union's members in its order, which says nothing
//! of the program: a literal checked with the wrong one is an error. So where a call doesn't fit
//! that way, its arguments are checked again with `A` and `B` left open, for them to say what each
//! is. Where that doesn't fit either, the order's errors are the ones reported.
//!
//! Left open, a literal may still need the expected type: `{ kind: "a" }` is an `Alpha` and `[]` a
//! `string[]` only where such a type is expected. So a parameter that a literal is given for takes
//! the one member of the union that the literal can be, and one that no argument says anything about
//! (`{ b: 3 }` for `{ a?: A; b?: B }`) takes what the others leave.
//!
//! Which way fits is remembered for a call, so that calls nested in each other's arguments don't
//! each try both again for every try of the one around them.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use super::args::Callable;
use super::assign_paths::strip_parens;
use super::trial_memo::NamedLocal;
use crate::body::forward_consts::pattern_names;
use crate::body::recheck::Mark;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};
use crate::infer::UntoldSlots;
use crate::types;

/// Is `e` a property, an element or a method call with nothing in it that takes a type from its place
/// (`s.length`, `xs[i]`, `s.slice(1)`)? Its type is its object's to give.
fn reads(e: &ast::Expr) -> bool {
    let plain = |e: &ast::Expr| {
        let e = strip_parens(e);
        matches!(
            e.kind,
            E::Lit(_) | E::Ident(_) | E::Unary { .. } | E::Binary { .. }
        ) || reads(e)
    };
    match &strip_parens(e).kind {
        E::Member { object, .. } => plain(object),
        E::Index { object, index, .. } => plain(object) && plain(index),
        E::Call { callee, args, .. } => {
            matches!(strip_parens(callee).kind, E::Member { .. })
                && reads(callee)
                && args.iter().all(plain)
        }
        _ => false,
    }
}

/// What a call's argument gives for a type parameter.
#[derive(Clone)]
struct Given<'a> {
    e: &'a ast::Expr,
    /// The parameters of the arrows around `e`: `x` in `(x) => x + 1`, whose type isn't known here,
    /// and which hide what has their name outside.
    hidden: Vec<&'a str>,
}

/// Does `e` say nothing of the type it is to have: `new Map()`, or a function that returns no value
/// (`() => { throw … }`)?
fn says_nothing(e: &ast::Expr) -> bool {
    struct Returns(bool);
    impl<'a> Visit<'a> for Returns {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0 |= matches!(s.kind, ast::StmtKind::Return(Some(_)));
        }
    }
    match &strip_parens(e).kind {
        E::New { args, .. } => args.is_empty(),
        E::Arrow {
            body: ast::ArrowBody::Block(b),
            ..
        } => {
            let mut found = Returns(false);
            visit::walk_block(b, &mut found);
            !found.0
        }
        _ => false,
    }
}

/// The name `e` starts with: `x` of `x.y.z`.
fn root_name(e: &ast::Expr) -> Option<&str> {
    match &strip_parens(e).kind {
        E::Ident(x) => Some(&x.name),
        E::Member { object, .. } => root_name(object),
        _ => None,
    }
}

/// One check of a call: the type arguments known before its arguments, the type expected of it and
/// the locals its arguments name.
pub(crate) type UntoldCall = (Vec<Option<TyId>>, TyId, Vec<NamedLocal>);

/// What an expected union leaves open of a call's type parameters, and the slots it does give.
pub(super) type Untold = (UntoldSlots, Vec<Option<TyId>>);

impl FnCx<'_, '_> {
    /// The type arguments of a call of `c`, some known (`slots`), that the expected type `exp` leaves
    /// open; `None` where it leaves none.
    pub(super) fn untold_context(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
        slots: &[Option<TyId>],
        exp: TyId,
    ) -> Option<Untold> {
        let mut named = vec![];
        types::collect_params(&self.cx.ty, c.ret, &mut named);
        if named.len() < 2 {
            return None;
        }
        let mut context = slots.to_vec();
        let open = self.cx.untold_slots(c.ret, exp, &mut context);
        if open.is_empty() {
            return None;
        }
        self.open_slots_of_literals(c, args, &open, &mut context);
        Some((open, context))
    }

    /// The arguments of the call, checked by `check` with the slots `context` gives, or with those
    /// that `untold` leaves open where only that fits (module docs). `context` is then the one used.
    /// `exp`: the type the slots were matched with, and all that is expected.
    pub(super) fn args_told_apart(
        &mut self,
        (c, args): (&Callable, &[ast::Expr]),
        (span, exp): (Span, Option<(TyId, TyId)>),
        slots: &mut Vec<Option<TyId>>,
        context: &mut Vec<Option<TyId>>,
        untold: Option<Untold>,
        check: impl Fn(
            &mut Self,
            &mut Vec<Option<TyId>>,
            (&[Option<TyId>], &UntoldSlots),
        ) -> Vec<hir::Expr>,
    ) -> Vec<hir::Expr> {
        let told = vec![];
        let (Some((open, apart)), Some(e)) = (untold, exp) else {
            return check(self, slots, (context, &told));
        };
        if self.order_fits_literals((c, args), &open, (context, &apart)) {
            return check(self, slots, (context, &told));
        }
        // Each is a string or a number whatever is expected, and the order says otherwise.
        if open
            .iter()
            .all(|(k, _)| self.surely_given((c, args), *k, &apart))
        {
            *context = apart;
            return check(self, slots, (context, &open));
        }
        // What decides the answer; asked for only where the call was checked before, or fails.
        let given = slots.clone();
        let this = |s: &mut Self| -> UntoldCall {
            let named = args.iter().flat_map(|a| s.named_local_types(a));
            (given.clone(), e.1, named.collect())
        };
        if self.untold_calls.contains_key(&span) {
            let this = this(self);
            let before = self.untold_calls[&span].iter().find(|(k, _)| *k == this);
            match before.map(|(_, way)| *way) {
                Some(true) => {
                    *context = apart;
                    return check(self, slots, (context, &open));
                }
                Some(false) => return check(self, slots, (context, &told)),
                None => {}
            }
        }
        let mark = Mark::here(self.cx);
        let temps = self.call_temps.len();
        for way in [false, true] {
            let (by, left) = match way {
                true => (&apart, &open),
                false => (&*context, &told),
            };
            let frames = self.trial_frames();
            let checked = check(self, slots, (by, left));
            if !mark.own_errors(self.cx) && self.call_result_fits(c, slots, by, &checked, e) {
                if way {
                    let this = this(self);
                    (self.untold_calls.entry(span).or_default()).push((this, true));
                    *context = apart;
                }
                return checked;
            }
            mark.rollback(self.cx);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
            slots.clone_from(&given);
            // What it remembered for a second check was found with these (`wrapped_args`).
            self.wrapper_calls.retain(|k, _| k.0 != span);
        }
        let this = this(self);
        (self.untold_calls.entry(span).or_default()).push((this, false));
        check(self, slots, (context, &told))
    }

    /// Does the result of a call of `c` with the arguments `checked` convert to `exp`?
    fn call_result_fits(
        &mut self,
        c: &Callable,
        slots: &[Option<TyId>],
        context: &[Option<TyId>],
        checked: &[hir::Expr],
        (exp, whole): (TyId, TyId),
    ) -> bool {
        let mut slots = slots.to_vec();
        self.prefer_context(c, &mut slots, context, checked, exp);
        self.cx.match_ty(c.ret, exp, &mut slots);
        let ret = self.cx.subst_known(c.ret, &slots);
        // `A | B` with a member in both keeps it twice, and doesn't convert (#7070).
        let core = self.cx.ty.core(ret).unwrap_or(ret);
        let mut seen = vec![];
        for m in self.cx.union_members(core).unwrap_or_default() {
            for m in self.cx.union_members(m).unwrap_or_else(|| vec![m]) {
                if seen.contains(&m) {
                    return false;
                }
                seen.push(m);
            }
        }
        // Member by member too: one may be a `null` the expected type takes.
        self.converts_to(ret, whole)
            || (!seen.is_empty() && seen.into_iter().all(|m| self.converts_to(m, whole)))
    }

    /// Has type parameter `k` its type in `apart` from an expression of that type whatever is
    /// expected, or from an object literal that can be no other member, so that nothing else would do?
    fn surely_given(
        &mut self,
        (c, args): (&Callable, &[ast::Expr]),
        k: u32,
        apart: &[Option<TyId>],
    ) -> bool {
        let Some(t) = apart[k as usize] else {
            return false;
        };
        let given = (args.iter().zip(&c.params)).find_map(|(a, p)| self.given_for(a, p.ty, k));
        given.is_some_and(|g| match &g.e.kind {
            E::Object(_) => true,
            E::Lit(_) => self.any_plain(t),
            _ => self.any_plain(t) && self.own_type(g.e, &g.hidden).is_some(),
        })
    }

    /// Is `t` the type of all strings, numbers or booleans?
    fn any_plain(&self, t: TyId) -> bool {
        t == self.cx.ty.str_ || t == self.cx.ty.bool_ || self.cx.ty.is_float(t)
    }

    /// Does the union's order (`by`) give each `open` type parameter the type of what is given for it
    /// (in `apart`)? Then there is nothing to try. Nor is there for an argument itself that has its
    /// own type whatever is expected.
    fn order_fits_literals(
        &mut self,
        (c, args): (&Callable, &[ast::Expr]),
        open: &UntoldSlots,
        (by, apart): (&[Option<TyId>], &[Option<TyId>]),
    ) -> bool {
        open.iter().all(|(k, _)| {
            let pick = apart[*k as usize];
            if pick.is_some() && by[*k as usize] == pick {
                return true;
            }
            args.iter().zip(&c.params).any(|(a, p)| {
                matches!(self.cx.ty.kind(p.ty), TyKind::Param(i) if i == k)
                    && match &strip_parens(a).kind {
                        E::Lit(_) => pick.is_some_and(|t| self.any_plain(t)),
                        _ => reads(a) || self.own_type(a, &[]).is_some(),
                    }
            })
        })
    }

    /// The type `e` has whatever is expected of it, where that shows without a check: a variable's,
    /// a call's of a function without type parameters, a text's, a comparison's.
    /// `hidden`: names that are something else here (`Given::hidden`).
    fn own_type(&mut self, e: &ast::Expr, hidden: &[&str]) -> Option<TyId> {
        use ast::BinaryOp as Op;
        let e = strip_parens(e);
        let (text, number, truth) = (self.cx.ty.str_, self.cx.ty.f64, self.cx.ty.bool_);
        match &e.kind {
            E::Ident(x) if hidden.contains(&x.name.as_str()) => None,
            E::Ident(x) => (self.peek_local_ty(&x.name)).or_else(|| self.constant_ty(x)),
            E::Call { callee, .. } if root_name(callee).is_some_and(|x| hidden.contains(&x)) => {
                None
            }
            E::Call { callee, .. } => (self.named_fn_sig(callee, true))
                .filter(|sig| !sig.generic)
                .and_then(|sig| sig.ret),
            E::Template { exprs, .. } if !exprs.is_empty() => Some(text),
            E::Unary { op, expr } => match op {
                ast::UnaryOp::Not => Some(truth),
                ast::UnaryOp::Neg => self.own_type(expr, hidden).filter(|t| *t == number),
                _ => None,
            },
            E::Binary { op, lhs, rhs } => match op {
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem | Op::Pow => {
                    let lit = |e: &ast::Expr| match &strip_parens(e).kind {
                        E::Lit(ast::Lit::Str(_)) => Some(text),
                        E::Lit(
                            ast::Lit::Int { suffix: None, .. }
                            | ast::Lit::Float { suffix: None, .. },
                        ) => Some(number),
                        _ => None,
                    };
                    let sides = [lhs, rhs].map(|e| {
                        (
                            lit(e).is_some(),
                            lit(e).or_else(|| self.own_type(e, hidden)),
                        )
                    });
                    // Two literals: their number may be an integer where one is expected.
                    let known = sides.iter().any(|(lit, _)| !lit);
                    match sides.map(|(_, t)| t) {
                        [a, b] if *op == Op::Add && [a, b].contains(&Some(text)) => Some(text),
                        [Some(a), Some(b)] if known && a == number && b == number => Some(number),
                        _ => None,
                    }
                }
                Op::Eq | Op::NotEq | Op::StrictEq | Op::StrictNotEq => Some(truth),
                Op::Lt | Op::LtEq | Op::Gt | Op::GtEq | Op::In => Some(truth),
                _ => None,
            },
            _ => None,
        }
    }

    /// Fill the slots of `context` that the call's expected result left `open` and that a literal
    /// among `args` is given for.
    pub(super) fn open_slots_of_literals(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
        open: &UntoldSlots,
        context: &mut [Option<TyId>],
    ) {
        for (k, members) in open {
            let given = (args.iter().zip(&c.params)).find_map(|(a, p)| self.given_for(a, p.ty, *k));
            if let Some(g) = given {
                context[*k as usize] = self.only_member(members, &g);
            }
        }
    }

    /// Fill the slots of `known` that the call's expected result left `open`, that argument `i` of
    /// `args` is checked with, and that no argument gives a value for: with the members of the union
    /// that the other type parameters don't take.
    pub(super) fn unsaid_slots(
        &mut self,
        c: &Callable,
        (args, i): (&[ast::Expr], usize),
        open: &UntoldSlots,
        known: &mut [Option<TyId>],
    ) {
        let mut here = vec![];
        types::collect_params(&self.cx.ty, c.params[i].ty, &mut here);
        let unknown = |k: &u32| known[*k as usize].is_none();
        if !open.iter().any(|(k, _)| here.contains(k) && unknown(k)) {
            return;
        }
        let given = |s: &mut Self, k: u32| {
            (args.iter().zip(&c.params)).find_map(|(a, p)| s.given_for(a, p.ty, k))
        };
        // Asked first: the types of the arguments themselves are asked for below, by trials.
        if !(open.iter()).any(|(k, _)| here.contains(k) && given(self, *k).is_none()) {
            return;
        }
        let bare = says_nothing(&args[i]);
        let mut told = known.to_vec();
        for (j, (a, p)) in args.iter().zip(&c.params).enumerate() {
            self.told_by_arrows(a, p.ty, &mut told);
            if let Some(t) = self.told_by_itself(a, bare && j != i) {
                self.cx.match_ty(p.ty, t, &mut told);
            }
        }
        let (mut unsaid, mut taken) = (vec![], vec![]);
        for (k, _) in open {
            match (told[*k as usize], given(self, *k)) {
                (Some(t), _) => {
                    taken.push(t);
                    if here.contains(k) {
                        known[*k as usize] = Some(t);
                    }
                }
                (None, None) => unsaid.push(*k),
                (None, Some(g)) => taken.extend(self.type_outside(&g)),
            }
        }
        // One that another argument may still tell: this argument has a type of its own.
        if !bare && unsaid.iter().any(|k| !here.contains(k)) {
            return;
        }
        let Some((_, members)) = open.iter().find(|(k, _)| unsaid.contains(k)) else {
            return;
        };
        let mut left = members.clone();
        for t in taken {
            let t = self.cx.widened(t);
            let of = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
            left.retain(|m| !of.contains(m));
        }
        while let Some(k) = unsaid.pop() {
            let t = match left.len() {
                // Any of them: the union stays what it is.
                0 => members.first().copied(),
                n if n > 1 && unsaid.is_empty() => Some(self.cx.union_of(
                    &std::mem::take(&mut left),
                    false,
                    args[i].span,
                )),
                _ => left.pop(),
            };
            if here.contains(&k) {
                known[k as usize] = t;
            }
        }
    }

    /// What `arg`, a parameter's of type `pty`, tells of type parameters by the types written in its
    /// arrows (`{ on: (e: string) => … }`).
    fn told_by_arrows(&mut self, arg: &ast::Expr, pty: TyId, told: &mut [Option<TyId>]) {
        let arg = strip_parens(arg);
        let pty = self.cx.ty.core(pty).unwrap_or(pty);
        match &arg.kind {
            E::Arrow { params, .. }
                if !params.is_empty() && params.iter().all(|p| p.ty.is_some() && !p.rest) =>
            {
                let have = self
                    .remembered_type(arg)
                    .map(|t| self.cx.ty.kind(t).clone());
                let want = self.cx.ty.kind(pty).clone();
                if let (
                    Some(TyKind::FnPtr { params: have, .. }),
                    TyKind::FnPtr { params: want, .. },
                ) = (have, want)
                {
                    for (w, h) in want.into_iter().zip(have) {
                        self.cx.match_ty(w, h, told);
                    }
                }
            }
            E::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::KeyValue(name, e) = p {
                        if let Some(t) = self.cx.member_field_ty(pty, &name.name) {
                            self.told_by_arrows(e, t, told);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The type `arg` has by itself, where it is `wanted` and says something.
    fn told_by_itself(&mut self, arg: &ast::Expr, wanted: bool) -> Option<TyId> {
        (wanted && !says_nothing(arg)).then(|| self.remembered_type(arg))?
    }

    /// The type of what is given, where it names no parameter of an arrow around it.
    fn type_outside(&mut self, g: &Given) -> Option<TyId> {
        if !g.hidden.is_empty() {
            let free = velt_syntax::scope::free_in_expr(g.e);
            if (free.iter()).any(|x| g.hidden.contains(&x.name.as_str())) {
                return None;
            }
        }
        self.remembered_type(g.e)
    }

    /// What the argument `arg` of a parameter of type `pty` gives for type parameter `k`: itself, or
    /// what a literal has in the place of `k` (`{ a: … }`, `[…]`, `() => …`).
    fn given_for<'a>(&mut self, arg: &'a ast::Expr, pty: TyId, k: u32) -> Option<Given<'a>> {
        let arg = strip_parens(arg);
        let pty = self.cx.ty.core(pty).unwrap_or(pty);
        match (&arg.kind, self.cx.ty.kind(pty).clone()) {
            (_, TyKind::Param(i)) => (i == k).then(|| Given {
                e: arg,
                hidden: vec![],
            }),
            (E::Array(es), TyKind::Array(t)) => es.iter().find_map(|e| self.given_for(e, t, k)),
            (
                E::Arrow {
                    params,
                    body,
                    is_async,
                    ..
                },
                TyKind::FnPtr { ret, .. },
            ) => {
                let ret = match self.cx.ty.kind(ret) {
                    TyKind::Promise(v, _) if *is_async => *v,
                    _ => ret,
                };
                let mut given = match body {
                    ast::ArrowBody::Expr(e) => self.given_for(e, ret, k),
                    // `{ return … }` alone: more could declare what the value names.
                    ast::ArrowBody::Block(b) => match &b.stmts[..] {
                        [ast::Stmt {
                            kind: ast::StmtKind::Return(Some(e)),
                            ..
                        }] => self.given_for(e, ret, k),
                        _ => None,
                    },
                }?;
                for p in params {
                    let mut names = vec![&p.name];
                    if let Some(p) = &p.pattern {
                        pattern_names(p, &mut names);
                    }
                    (given.hidden).extend(names.iter().map(|x| x.name.as_str()));
                }
                Some(given)
            }
            (E::Object(props), _) => props.iter().find_map(|p| {
                let ast::ObjectProp::KeyValue(name, e) = p else {
                    return None;
                };
                let t = self.cx.member_field_ty(pty, &name.name)?;
                self.given_for(e, t, k)
            }),
            _ => None,
        }
    }

    /// The one of `members` that the literal `g` can be, or whose type `g` has whatever is expected;
    /// none for another expression.
    fn only_member(&mut self, members: &[TyId], g: &Given) -> Option<TyId> {
        let e = strip_parens(g.e);
        let of_kind = |s: &Self, is: &dyn Fn(&TyKind) -> bool| -> Vec<TyId> {
            (members.iter().copied())
                .filter(|m| is(s.cx.ty.kind(*m)))
                .collect()
        };
        let fit = match &e.kind {
            E::Object(props) => self.members_of_shape(members, props),
            E::Array(_) => of_kind(self, &|t| matches!(t, TyKind::Array(_) | TyKind::Tuple(_))),
            E::Arrow { .. } => of_kind(self, &|t| matches!(t, TyKind::FnPtr { .. })),
            E::New { class, args } if args.is_empty() => self.members_of_class(members, class),
            E::Cond { then, els, .. } => {
                let [then, els] = [then, els].map(|e| {
                    let hidden = g.hidden.clone();
                    self.only_member(members, &Given { e, hidden })
                });
                return then.filter(|t| Some(*t) == els);
            }
            E::Ident(_) | E::Call { .. } | E::Template { .. } | E::Binary { .. }
                if self.own_type(e, &g.hidden).is_some() =>
            {
                let own = self.own_type(e, &g.hidden);
                (members.iter().copied())
                    .filter(|m| Some(*m) == own)
                    .collect()
            }
            _ => {
                let lit = crate::body::narrow::literal_of(e)?;
                let mut fit: Vec<TyId> = vec![];
                for &m in members {
                    let is = (self.cx.lit_value(m))
                        .is_some_and(|v| crate::literals::lit_matches(&v, &lit));
                    if is {
                        fit.push(m);
                    }
                }
                let number = matches!(e.kind, E::Unary { .. })
                    || matches!(
                        e.kind,
                        E::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. })
                    );
                if let (true, E::Lit(ast::Lit::Str(_))) = (fit.is_empty(), &e.kind) {
                    fit = of_kind(self, &|t| matches!(t, TyKind::Str));
                }
                if fit.is_empty() && number {
                    fit = (members.iter().copied())
                        .filter(|m| self.cx.ty.is_int(*m) || self.cx.ty.is_float(*m))
                        .collect();
                }
                fit
            }
        };
        match fit[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Those of `members` that are an instance of the class `written` names without type arguments
    /// (`new Map()`).
    fn members_of_class(&self, members: &[TyId], written: &ast::TypeExpr) -> Vec<TyId> {
        let ast::TypeExprKind::Named { path, args } = &written.kind else {
            return vec![];
        };
        let (Some(name), true) = (path.last(), args.is_empty()) else {
            return vec![];
        };
        let named = |t: &TyId| match self.cx.ty.kind(*t) {
            TyKind::Map(..) => name.name == "Map",
            TyKind::Adt(d, _) => self.cx.adt(*d).is_some_and(|a| a.name == name.name),
            _ => false,
        };
        members.iter().copied().filter(named).collect()
    }
}
