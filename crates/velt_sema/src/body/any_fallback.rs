//! The `any` of `x || a` with `x: T` and `a: any` (#5458), and of `a && x`. The value is `a`'s as it is, as in
//! TypeScript, where converting it to `T` would stop a program whose `a` holds something else.
//! Its type is an `any` that remembers `T` ([`crate::types::Types::any_or`]), so inference spreads
//! it: to a variable, a result type, an element. Most uses take an `any`. One that doesn't yet
//! (`switch (v) { case "a": … }`, `xs[v]`, `v.map((x) => …)` without a type on `x`) converts it to
//! `T`, checked at run time.
//!
//! Which uses those are is found by checking: an expression or statement that reports an error
//! with such an `any` among its operands is noted, and the body is checked again with the operands
//! of the noted ones converted ([`decide`]), until nothing new is noted. What is then still an
//! error is one with the type `T`, too.
//!
//! A use that checks but stops at run time for a `T` in an `any` (#924) is made for a `T` and for
//! another value (any_branches.rs), or always converts ([`always_converted`]): a `T` other than an
//! array that is walked, a standard library class passed on, an array method of
//! [`NOT_THROUGH_ANY`].

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::{FnCx, Want};
use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H, LocalId, TyId, TyKind};

/// The methods of arrays that a call through `any` doesn't have (#924).
const NOT_THROUGH_ANY: [&str; 10] = [
    "entries",
    "findLast",
    "findLastIndex",
    "flat",
    "keys",
    "toReversed",
    "toSorted",
    "toSpliced",
    "values",
    "with",
];

/// How many times a body is checked again: a use may convert where its operand was declared, and
/// that where the one it was made from was.
pub(super) const PASSES: usize = 12;

/// The uses of one body, while it is checked.
#[derive(Clone, Default)]
pub(crate) struct AnyUses {
    /// The body is the standard library's, which has none.
    pub(super) off: bool,
    /// The noted expressions and statements, whose operands convert.
    pub(super) decided: FxHashSet<Span>,
    /// Those this check notes.
    pub(super) found: Vec<Span>,
    /// The innermost expression or statement being checked.
    node: Node,
    /// How many uses made for each case of a value the check is in (any_branches.rs).
    pub(super) cases: u32,
    /// The use being checked is that of the other case: a few calls, so that the code around it
    /// stays small (a loop with it is split by the case once).
    pub(super) rare: bool,
    /// Variables of such uses' results, which aren't told apart again.
    pub(super) rare_results: FxHashSet<LocalId>,
    /// The `const`s the loops being checked are made twice for, by loop (any_loops.rs).
    pub(super) split_loops: Vec<Vec<LocalId>>,
    /// The use being made for each case is a statement.
    pub(super) statement: bool,
    /// The diagnostics looked at already.
    seen: usize,
    /// The declarations whose initializer has such an `any` in it, by the variable's place.
    origins: FxHashMap<Span, Span>,
}

/// What the check of an expression adds to an [`AnyUses`], as it was before.
pub(super) struct Noted {
    node: Node,
    found: usize,
    cases: u32,
    statement: bool,
}

impl AnyUses {
    /// Is the use being checked rarely run?
    pub(super) fn is_rare(&self) -> bool {
        self.rare
    }

    pub(super) fn noted(&self) -> Noted {
        Noted {
            node: self.node.clone(),
            found: self.found.len(),
            cases: self.cases,
            statement: self.statement,
        }
    }

    pub(super) fn restore(&mut self, n: Noted) {
        self.node = n.node;
        self.found.truncate(n.found);
        (self.cases, self.statement) = (n.cases, n.statement);
    }
}

/// One expression or statement being checked.
#[derive(Clone, Default)]
pub(crate) struct Node {
    converts: bool,
    /// The operands that are walked: what each remembers converts, unless it is an array.
    walked: Vec<Span>,
    /// Those passed on: a standard library class or a promise converts.
    passed: Vec<Span>,
    /// Calls in an array literal passed to a method of `Promise`, for that literal's `passed`: a
    /// promise held in an `any` is not waited for yet (#3425).
    promises: Vec<Span>,
    /// The receiver of a method in [`NOT_THROUGH_ANY`]: an array converts.
    receiver: Option<Span>,
    /// It has an operand of such a type.
    any_operand: bool,
    /// Its operands that don't convert themselves (`v.k`, `new Box(v)`, a variable holding one):
    /// where the `any` they are made from does.
    made: Vec<Span>,
    /// It, or a part of it that is not noted for it, reported an error.
    failed: bool,
}

impl AnyUses {
    /// Those of a body of `module`, before its check.
    pub(super) fn of(cx: &Ctx, module: usize) -> Self {
        AnyUses {
            off: cx.scopes.get(module).is_some_and(|m| m.is_std),
            ..Self::default()
        }
    }
}

/// Whether the last check of `def`'s body, which reported errors when `failed`, noted a use that
/// was not noted before (the body is checked again).
pub(crate) fn decide(cx: &mut Ctx, def: DefId, failed: bool) -> bool {
    let found = cx.any_uses_found.remove(&def).unwrap_or_default();
    if !failed || found.is_empty() {
        return false;
    }
    let decided = cx.any_uses.entry(def).or_default();
    let before = decided.len();
    decided.extend(found);
    decided.len() > before
}

impl Ctx<'_> {
    /// The anonymous object type of `fields` when one holds an `any` that remembers a type: that
    /// of the plain `any`s, with what they remember kept beside it ([`Ctx::any_fields`]).
    pub(crate) fn anon_def_of_any(
        &mut self,
        fields: &[ShapeField],
        module: usize,
    ) -> Option<(DefId, Vec<TyId>)> {
        if !self.ty.has_any_fallbacks() {
            return None;
        }
        let mut plain = fields.to_vec();
        for f in &mut plain {
            f.ty = self.ty.without_fallbacks(f.ty, false);
        }
        if (plain.iter().zip(fields)).all(|(p, f)| p.ty == f.ty) {
            return None;
        }
        let (d, args) = self.anon_def_with(&plain, module);
        for f in fields {
            let typed = self.ty.without_fallbacks(f.ty, true);
            if typed != f.ty {
                let key = (d, f.name.clone());
                self.any_fields.entry(key).or_insert(typed);
            }
        }
        Some((d, args))
    }
}

impl FnCx<'_, '_> {
    /// Starts the check of the expression or statement at `span`, with what it converts whatever
    /// its check finds.
    pub(super) fn any_node(&mut self, span: Span, always: Node) -> Node {
        // A trial that was undone dropped its diagnostics.
        self.any_uses.seen = self.any_uses.seen.min(self.cx.diags.len());
        self.any_errors();
        let decided = &self.any_uses.decided;
        let mut always = always;
        let promises = &self.any_uses.node.promises;
        always.passed.extend(
            promises
                .iter()
                .filter(|p| span.file == p.file && span.lo <= p.lo && p.hi <= span.hi),
        );
        let node = Node {
            converts: !decided.is_empty() && decided.contains(&span),
            ..always
        };
        std::mem::replace(&mut self.any_uses.node, node)
    }

    /// Ends the check [`Self::any_node`] started: notes the node at `span` when it is the
    /// innermost with such an operand around an error. Returns whether it has such an operand, or
    /// one made from one.
    pub(super) fn any_node_end(&mut self, span: Span, outer: Node) -> bool {
        self.any_errors();
        let mut node = std::mem::replace(&mut self.any_uses.node, outer);
        let has = node.any_operand || !node.made.is_empty();
        if node.failed {
            let decided = &self.any_uses.decided;
            node.made.retain(|s| !decided.contains(s));
            if node.any_operand && !node.converts {
                self.any_uses.found.push(span);
            } else if !node.made.is_empty() {
                self.any_uses.found.append(&mut node.made);
            } else {
                self.any_uses.node.failed = true;
            }
        }
        has
    }

    /// Checks statement `s` as a node of its own, and notes the variables it declares from such an
    /// `any`.
    pub(super) fn stmt_noting_any(&mut self, s: &ast::Stmt, out: &mut Vec<hir::Stmt>) {
        let node = (!self.any_uses.off).then(|| self.any_node(s.span, always_converted_in(s)));
        self.stmt_inner(s, out);
        if node.is_some_and(|node| self.any_node_end(s.span, node)) {
            self.any_origin(s);
        }
    }

    /// Notes that the statement `s` declares its variables from such an `any`.
    pub(super) fn any_origin(&mut self, s: &ast::Stmt) {
        if let ast::StmtKind::Var(v) = &s.kind {
            self.any_origin_of(&v.pattern, s.span);
        }
    }

    fn any_origin_of(&mut self, p: &ast::Pattern, from: Span) {
        use ast::PatternKind as P;
        let rest = match &p.kind {
            P::Ident(id) => Some(id),
            P::Wildcard => None,
            P::Object { fields, rest } => {
                fields.iter().for_each(|(_, p)| self.any_origin_of(p, from));
                rest.as_ref()
            }
            P::Array { elems, rest } => {
                elems.iter().for_each(|p| self.any_origin_of(p, from));
                rest.as_ref()
            }
            P::Default { pattern, .. } => return self.any_origin_of(pattern, from),
        };
        if let Some(id) = rest {
            self.any_uses.origins.insert(id.span, from);
        }
    }

    /// Marks the node being checked when an error was reported since the last look.
    fn any_errors(&mut self) {
        let uses = &mut self.any_uses;
        let len = self.cx.diags.len();
        if len > uses.seen {
            uses.node.failed |= self.cx.diags[uses.seen..].iter().any(|d| d.is_error());
        }
        uses.seen = len;
    }

    /// The operand `h`, checked from the expression at `span`, of the node being checked:
    /// converted to what its `any` remembers when the node takes no `any`. `made`: a part of it
    /// is such an `any`.
    pub(super) fn any_operand(
        &mut self,
        h: hir::Expr,
        span: Span,
        want: Want,
        made: bool,
    ) -> hir::Expr {
        if !self.cx.ty.has_any_fallbacks() {
            return h;
        }
        let typed = self.remembered(&h);
        let converts = typed != h.ty && self.converts_whole(h.ty);
        if !converts {
            let from = match h.kind {
                H::Local(l, _) => {
                    let decl = self.f.locals.get(l.0 as usize).map(|l| l.span);
                    decl.and_then(|d| self.any_uses.origins.get(&d).copied())
                }
                _ => made.then_some(span),
            };
            if let Some(from) = from.filter(|_| typed != h.ty || self.any_inside(h.ty)) {
                self.any_uses.node.made.push(from);
                // Its own check converts it, when this one fails for it still.
                if self.any_uses.node.converts && !self.any_uses.decided.contains(&from) {
                    self.any_uses.found.push(from);
                }
            }
            return h;
        }
        self.any_uses.node.any_operand = true;
        let node = &self.any_uses.node;
        let array = self.cx.ty.array_elem(typed).is_some();
        let passed = node.passed.contains(&span) && self.std_object(typed);
        let always = match array {
            true => node.receiver == Some(span),
            false => passed || node.walked.contains(&span),
        };
        if (!node.converts && !always) || want == Want::BorrowMut {
            return h;
        }
        let Some(any) = self.any_ty() else {
            return h;
        };
        if self.cx.ty.any_fallbacks.contains_key(&h.ty) {
            return self.coerce(h, typed);
        }
        let mut h = h;
        h.ty = self.cx.ty.without_fallbacks(h.ty, false);
        let h = self.coerce(h, any);
        self.coerce(h, typed)
    }

    /// Is `t` a class of the standard library or a promise?
    fn std_object(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Promise(..) | TyKind::Map(..) => true,
            TyKind::Adt(d, _) => (self.cx.adt(*d))
                .is_some_and(|a| a.kind == hir::AdtKind::Class && self.cx.scopes[a.module].is_std),
            _ => false,
        }
    }

    /// Does a value of type `t` convert to what the `any`s in it remember: is it one, or an
    /// array, a tuple, an option or a promise of them?
    fn converts_whole(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Promise(e, _) => {
                !self.any_inside(*e) || self.converts_whole(*e)
            }
            TyKind::Tuple(es) => es
                .iter()
                .all(|e| !self.any_inside(*e) || self.converts_whole(*e)),
            _ => self.is_any(t),
        }
    }

    /// The initializer `h` of the `let` `name` (`None`: of a module): an `x || a` converts to the
    /// type of `x` when the variable is assigned again. Such a variable has one type: held as
    /// an `any`, `i++` or `s += t` in a loop would box each value it takes.
    pub(super) fn let_of_any(&mut self, h: hir::Expr, name: Option<&str>) -> hir::Expr {
        let Some(&(_, typed)) = self.cx.ty.any_fallbacks.get(&h.ty) else {
            return h;
        };
        let assigned = name.is_none_or(|n| {
            self.f.assign_ends.contains_key(n) || self.f.closure_assigned.contains_key(n)
        });
        match assigned {
            true => self.coerce(h, typed),
            false => h,
        }
    }

    /// Is there an `any` in `t`, or an object type with a field that remembers a type?
    fn any_inside(&self, t: TyId) -> bool {
        let mut any = false;
        let defs = self.cx.any.map(|a| a.any);
        self.cx.ty.visit(t, &mut |k| {
            any |= match k {
                TyKind::Dyn(d, _) => Some(*d) == defs,
                TyKind::Adt(d, _) => self.cx.any_fields.keys().any(|(f, _)| f == d),
                _ => false,
            }
        });
        any
    }

    /// The type of `h` with what each `any` in it remembers in its place, that of an object
    /// type's field from [`Ctx::any_fields`].
    fn remembered(&mut self, h: &hir::Expr) -> TyId {
        let typed = self.cx.ty.without_fallbacks(h.ty, true);
        let H::Field { base, index, .. } = &h.kind else {
            return typed;
        };
        if typed != h.ty || self.cx.any_fields.is_empty() {
            return typed;
        }
        let TyKind::Adt(d, _) = *self.cx.ty.kind(base.ty) else {
            return typed;
        };
        let name = (self.cx.adt(d)).and_then(|a| a.fields.get(*index as usize));
        let key = name.map(|f| (d, f.name.clone()));
        (key.and_then(|k| self.cx.any_fields.get(&k).copied())).unwrap_or(typed)
    }

    /// The value `v` and default `d` of `v ?? d` (or `v || d` of a nullable `v`) when `d` is an
    /// `any`: both as one that remembers `v`'s type, which is returned too.
    pub(super) fn any_default_join(
        &mut self,
        v: hir::Expr,
        d: hir::Expr,
    ) -> (hir::Expr, hir::Expr, Option<TyId>) {
        let other = !self.is_any(d.ty) || self.cx.dynamic(v.ty).is_some();
        if other || !self.keeps_any(v.ty) {
            return (v, d, None);
        }
        let any = self.any_or(d.ty, v.ty);
        (self.coerce(v, any), self.coerce(d, any), Some(any))
    }

    /// [`Self::any_default_join`] of the operands of `left || r` or `left && r` (`is_and`), where `exp` is
    /// expected.
    pub(super) fn any_logical_join(
        &mut self,
        is_and: bool,
        left: hir::Expr,
        r: hir::Expr,
        exp: Option<TyId>,
    ) -> (hir::Expr, hir::Expr, Option<TyId>) {
        if self.is_any(left.ty) {
            // `o.n && f()` is `o.n` where that is falsy, a `0` or `null` too: what is expected takes it,
            // not `f()`'s type.
            let wanted = exp;
            let exp = exp.filter(|&e| is_and && e != r.ty && !self.cx.ty.has_error(e));
            if let Some(e) = exp.filter(|_| !self.cx.ty.is_bottom(r.ty)) {
                let both = (
                    self.try_coerce(left.clone(), e),
                    self.try_coerce(r.clone(), e),
                );
                if let (Ok(left), Ok(r)) = both {
                    return (left, r, Some(e));
                }
            }
            // `id(o.n && f())` with an `f` that gives nothing: `o.n` as it is, or `undefined`.
            let unit = self.cx.ty.unit;
            if is_and && r.ty == unit && wanted.is_some_and(|e| e != unit) {
                let (r, any) = (self.void_as_undefined(r), left.ty);
                return (left, self.coerce(r, any), Some(any));
            }
            // Where nothing is expected the value is an `any`, as in TypeScript, that remembers `r`'s type
            // for what asks for it, as that of `left || r` with an `any` on the right does. A call that gives
            // nothing is `undefined` there.
            let typed = self.cx.dynamic(r.ty).is_none() && !self.cx.ty.is_bottom(r.ty);
            if is_and && wanted.is_none() && typed && self.keeps_any(r.ty) {
                let any = self.any_or(left.ty, r.ty);
                return (self.coerce(left, any), self.coerce(r, any), Some(any));
            }
            return (left, r, None);
        }
        if !is_and {
            return self.any_default_join(left, r);
        }
        if !self.is_any(r.ty) || !self.keeps_any(left.ty) {
            return (left, r, None);
        }
        let any = r.ty;
        (self.coerce(left, any), r, Some(any))
    }

    /// The right operand `r`, checked from `rhs`, of a left one of type `left`, as the `any` it
    /// is where it was converted to an expected type (`unconverted_any`).
    pub(super) fn any_right(&mut self, left: TyId, r: hir::Expr, rhs: &ast::Expr) -> hir::Expr {
        match self.keeps_any(left) {
            true => self.unconverted_any(r, rhs),
            false => r,
        }
    }

    /// Is `x || a` with an `any` `a` that `any`, for an `x` of type `left`? Not (yet) when that
    /// is an array, a tuple, a record or an object type, or has one as a member: every use of the `any`
    /// would read it by name. There `a` converts to `left`, as in the standard library's code.
    fn keeps_any(&mut self, left: TyId) -> bool {
        if self.any_uses.off {
            return false;
        }
        let left = self.present_payload(left).unwrap_or(left);
        if self.cx.lit_value(left).is_none() {
            if let Some(members) = self.cx.union_members(left) {
                return members.into_iter().all(|m| self.keeps_any(m));
            }
        }
        match self.cx.ty.kind(left) {
            TyKind::Array(_) | TyKind::Tuple(_) => false,
            TyKind::Adt(d, _) => {
                // An enum has no fields.
                let class = (self.cx.adt(*d)).is_none_or(|a| a.kind == hir::AdtKind::Class);
                let list = self.cx.ty.array_elem(left).is_some();
                class && !list && self.record_args(left).is_none()
            }
            TyKind::Dyn(..) => self.cx.dynamic(left).is_some(),
            _ => true,
        }
    }

    /// `h` as `exp` when an `any` that remembers a type is in either's type, which converts as an
    /// `any`; `Err(h)`: there is none.
    pub(super) fn coerce_remembering(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<Result<hir::Expr, hir::Expr>, hir::Expr> {
        match h.ty != exp && self.cx.ty.remember(h.ty, exp) {
            true => Ok(self.any_as(h, exp)),
            false => Err(h),
        }
    }

    /// `h` as `exp`, as an `any` converts, in its branches when it is written with them
    /// (any_branches.rs).
    fn any_as(&mut self, mut h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        // An overloaded function's result where another object type than the first signature's
        // result is expected, which that converts to (one with fewer of its fields): by way of it.
        if let Some(first) = self.cx.ty.overload_first(h.ty) {
            if exp != first && self.cx.is_object_type(exp) {
                if let Ok(typed) = self.any_as(h.clone(), first) {
                    if let Ok(h) = self.try_coerce(typed, exp) {
                        return Ok(h);
                    }
                }
            }
        }
        let remembers = self.cx.ty.any_fallbacks.contains_key(&h.ty);
        if remembers && self.cx.dynamic(exp).is_none() {
            h = match self.any_branches(h, exp) {
                Ok(h) => return Ok(h),
                Err(h) => h,
            };
        }
        h.ty = self.cx.ty.without_fallbacks(h.ty, false);
        let plain = self.cx.ty.without_fallbacks(exp, false);
        let mut h = self.try_coerce(h, plain)?;
        h.ty = exp;
        Ok(h)
    }

    /// The type of `x || a` with an `any` `a`: an `any` that remembers `left`, the type of `x`.
    /// The standard library's own code converts `a` as it always did.
    pub(super) fn any_or(&mut self, any: TyId, left: TyId) -> TyId {
        match self.remembered_type_of(left) {
            Some(left) if !self.cx.maybe_dynamic(left) => {
                let any = self.cx.ty.without_fallbacks(any, false);
                self.cx.ty.any_or(any, left)
            }
            _ => any,
        }
    }

    /// [`Self::any_or`] of what a call of an overloaded function gives (`expr/overload_any.rs`),
    /// whose first signature gives a `first`.
    pub(super) fn any_or_first(&mut self, any: TyId, first: TyId) -> TyId {
        match self.remembered_type_of(first) {
            Some(first) if !self.cx.maybe_dynamic(first) => {
                let any = self.cx.ty.without_fallbacks(any, false);
                self.cx.ty.overload_any(any, first)
            }
            _ => any,
        }
    }

    /// `left` as an `any` remembers it; `None` when it says nothing.
    fn remembered_type_of(&mut self, left: TyId) -> Option<TyId> {
        let left = self.cx.widened(left);
        let left = self.cx.ty.without_fallbacks(left, true);
        let nothing = self.cx.ty.is_bottom(left) || left == self.cx.ty.unit;
        (!nothing).then_some(left)
    }
}

/// What the operands of `e` convert to whatever its check finds.
pub(super) fn always_converted(e: &ast::Expr) -> Node {
    let mut node = Node::default();
    match &e.kind {
        E::Array(es) => node.lists(es),
        E::New { args, .. } => node.lists(args),
        E::Call { callee, args, .. } => {
            node.lists(args);
            match &callee.kind {
                E::Member { object, prop, .. } => {
                    let name = prop.name.as_str();
                    if matches!(&object.kind, E::Ident(id) if id.name == "Promise") {
                        node.promises = listed_calls(args);
                    }
                    node.receiver = (NOT_THROUGH_ANY.contains(&name)).then_some(object.span);
                }
                // A function of the program's takes an `any` where it says so.
                _ => node.passed.clear(),
            }
        }
        _ => {}
    }
    node
}

/// The calls that are elements of the array literals in `args`.
fn listed_calls(args: &[ast::Expr]) -> Vec<Span> {
    let lists = args.iter().filter_map(|a| match &a.kind {
        E::Array(es) => Some(es),
        _ => None,
    });
    let calls = lists.flatten().filter(|e| matches!(e.kind, E::Call { .. }));
    calls.map(|e| e.span).collect()
}

impl Node {
    /// The values of the list `es`, and those spread in it.
    fn lists(&mut self, es: &[ast::Expr]) {
        for e in es {
            match &e.kind {
                E::Spread(inner) => self.walked.push(inner.span),
                E::Ident(_) | E::Paren(_) => self.passed.push(e.span),
                _ => {}
            }
        }
    }
}

/// [`always_converted`] of a statement: what a `for...of` walks, or an array pattern takes apart.
pub(super) fn always_converted_in(s: &ast::Stmt) -> Node {
    let walked = match &s.kind {
        ast::StmtKind::ForOf { iter, .. } => vec![iter.span],
        ast::StmtKind::Var(v) if matches!(v.pattern.kind, ast::PatternKind::Array { .. }) => {
            v.init.iter().map(|e| e.span).collect()
        }
        _ => vec![],
    };
    Node {
        walked,
        ..Node::default()
    }
}
