//! Destructuring assignment (#1227): `[a, b] = [b, a]`, `({ x, y: o.y, z = 0 } = p)`,
//! `[first, ...rest] = xs`, nested and with defaults, as in JavaScript. The target is taken apart
//! by a declaration of hidden variables, which then are assigned to the places the target
//! names, in order:
//!
//! ```text
//! { const [<d0>, { y: <d1>, z: <d2> = undefined }] = value;
//!   a = <d0>; o.y = <d1>; z = #undefined_or(<d2>, 0); }
//! ```
//!
//! so the rest and the checks are those of declarations (`pattern_defaults`, `object_rest`).
//! A place with a default is bound as `T | undefined` (a default of `undefined`), and the
//! default is applied when its place is assigned, `place = #undefined_or(<dN>, default)`: as
//! in JavaScript, a default sees the places assigned before it and runs after the targets
//! before it are evaluated (`[a, b = a] = [5]` gives `b` 5). A nested pattern with a default
//! (`[{ x } = d] = xs`) is taken apart from its hidden variable when its turn comes. The
//! assignment has no value: used as one, it is an error (`value_use_message`). A hole
//! (`[a, , b] = xs`) is an element the pattern skips.
//!
//! A write to a field or an element may change what the pattern reads after it
//! (`({ a: o.b, b: o.a } = o)`, `[xs[1], xs[0]] = xs`). There each part of the value is read when
//! its turn comes, from a hidden variable that holds the value, by a declaration of its own where it
//! has a default or a pattern (`({ a: o.b, b: o.a = 0 } = o)`, `assign_in_turn`):
//!
//! ```text
//! { const <d> = o; o.b = <d>.a; const { b: <d1> = undefined } = <d>; o.a = #undefined_or(<d1>, 0); }
//! ```
//!
//! `{ a = 1 }` (TypeScript's shorthand property initializer) parses as `a: a = 1` with the
//! assignment starting at the key; outside an assignment pattern it is an error (TS1312).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H};

/// Is `p` the shorthand property initializer `a = 1` (`{ a = 1 }`, module docs)?
pub(super) fn cover_init(p: &ast::ObjectProp) -> Option<(&ast::Ident, &ast::Expr)> {
    let ast::ObjectProp::KeyValue(k, v) = p else {
        return None;
    };
    match &v.kind {
        ast::ExprKind::Assign {
            op: None,
            target,
            value,
        } if v.span.lo == k.span.lo
            && matches!(&target.kind, ast::ExprKind::Ident(t) if t.name == k.name) =>
        {
            Some((k, value))
        }
        _ => None,
    }
}

/// Can a place `t` writes be one that `t` reads after it? In JavaScript each part of the value is
/// read when its turn comes, so in `({ a: o.b, b: o.a } = o)` the second read sees the first
/// write. A write to a variable changes no object, one to a field or an element may.
fn reads_after_write(t: &ast::Expr) -> bool {
    let mut places = vec![];
    if !writes_objects(t, &mut places) {
        return false;
    }
    places.pop();
    places.contains(&true)
}

/// Adds to `out`, for each place `t` writes in order, whether it is a field or an element. False
/// for a target with a part that is no place.
fn writes_objects(t: &ast::Expr, out: &mut Vec<bool>) -> bool {
    use ast::ExprKind as E;
    match &t.kind {
        E::Paren(x) | E::Spread(x) => return writes_objects(x, out),
        E::Assign {
            op: None, target, ..
        } => return writes_objects(target, out),
        E::Ident(_) => out.push(false),
        E::Member { .. } | E::Index { .. } => out.push(true),
        E::Array(items) => return items.iter().all(|x| is_hole(x) || writes_objects(x, out)),
        E::Object(props) => {
            return props.iter().all(|p| match p {
                ast::ObjectProp::KeyValue(_, v) => writes_objects(v, out),
                ast::ObjectProp::Shorthand(_) => {
                    out.push(false);
                    true
                }
                ast::ObjectProp::Spread(r) => match computed_key(r) {
                    Some((_, v)) => writes_objects(v, out),
                    None => writes_objects(r, out),
                },
                _ => false,
            });
        }
        _ => return false,
    }
    true
}

/// The value of element `i` or property `key` of the literal `value`, when it is one that
/// names it.
fn literal_part<'e>(value: Option<&'e ast::Expr>, at: Part) -> Option<&'e ast::Expr> {
    match (&without_parens(value?).kind, at) {
        (ast::ExprKind::Array(xs), Part::Element(i)) => {
            let before = xs.get(..=i)?;
            let spread = |x: &ast::Expr| matches!(x.kind, ast::ExprKind::Spread(_));
            (!before.iter().any(spread)).then(|| &before[i])
        }
        (ast::ExprKind::Object(ps), Part::Property(key)) => ps.iter().rev().find_map(|p| match p {
            ast::ObjectProp::KeyValue(k, v) if k.name == key => Some(v),
            _ => None,
        }),
        _ => None,
    }
}

/// Which part of a value (`literal_part`).
enum Part<'a> {
    Element(usize),
    Property(&'a str),
}

/// Is `value` an array or object literal, a new value no place of the target is part of?
fn is_literal(value: &ast::Expr) -> bool {
    matches!(
        without_parens(value).kind,
        ast::ExprKind::Array(_) | ast::ExprKind::NumArray(_) | ast::ExprKind::Object(_)
    )
}

fn without_parens(mut e: &ast::Expr) -> &ast::Expr {
    while let ast::ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    e
}

/// One place a destructuring assignment writes, in order (module docs).
#[derive(Clone)]
struct Step {
    /// The hidden variable holding the value for the place.
    name: String,
    /// The place (a variable, field or element), or a nested pattern with a default, which is
    /// taken apart from the hidden variable when its turn comes.
    place: ast::Expr,
    /// The default, applied when the hidden variable is `undefined`.
    default: Option<ast::Expr>,
}

/// A target turned into a pattern: the pattern, and the places its hidden variables go to.
struct Split {
    steps: Vec<Step>,
    at: u32,
    /// Computed keys other than a name or a literal, reported once each.
    bad_keys: Vec<Span>,
}

impl Split {
    fn hidden(&mut self, place: &ast::Expr, default: Option<&ast::Expr>) -> ast::Pattern {
        let name = format!("<destructured {} {}>", self.at, self.steps.len());
        let span = place.span;
        self.steps.push(Step {
            name: name.clone(),
            place: place.clone(),
            default: default.cloned(),
        });
        let id = pattern_of(ast::PatternKind::Ident(ident(&name, span)), span);
        match default {
            // Bound as `T | undefined` (a default of `undefined`); the real default is applied
            // when the place is assigned, after the places before it.
            Some(d) => {
                let undefined = expr_of(ast::ExprKind::Lit(ast::Lit::Undefined), d.span);
                pattern_of(
                    ast::PatternKind::Default {
                        pattern: Box::new(id),
                        value: Box::new(undefined),
                    },
                    span,
                )
            }
            None => id,
        }
    }

    /// The pattern for a target `t` inside another: one that may read what it, or a place before
    /// it, wrote is taken apart when its turn comes, like one with a default. `value` is what it is given, when a
    /// literal shows it.
    fn nested(&mut self, t: &ast::Expr, value: Option<&ast::Expr>) -> Option<ast::Pattern> {
        let t = without_parens(t);
        let pattern = matches!(
            t.kind,
            ast::ExprKind::Array(_) | ast::ExprKind::NumArray(_) | ast::ExprKind::Object(_)
        );
        if pattern && !value.is_some_and(is_literal) {
            let wrote = |s: &Step| {
                let mut places = vec![];
                writes_objects(&s.place, &mut places);
                places.contains(&true)
            };
            if reads_after_write(t) || self.steps.iter().any(wrote) {
                return Some(self.hidden(t, None));
            }
        }
        self.pattern(t, value)
    }

    /// The pattern for target `t`, or `None` for a target no pattern can express. `value` as in
    /// `nested`.
    fn pattern(&mut self, t: &ast::Expr, value: Option<&ast::Expr>) -> Option<ast::Pattern> {
        use ast::ExprKind as E;
        let kind = match &t.kind {
            E::Paren(inner) => return self.pattern(inner, value),
            E::Ident(_) | E::Member { .. } | E::Index { .. } => return Some(self.hidden(t, None)),
            E::Assign {
                op: None,
                target,
                value: default,
            } => {
                let mut inner = &**target;
                while let E::Paren(x) = &inner.kind {
                    inner = x;
                }
                return match &inner.kind {
                    E::Ident(_)
                    | E::Member { .. }
                    | E::Index { .. }
                    | E::Array(_)
                    | E::NumArray(_)
                    | E::Object(_) => Some(self.hidden(inner, Some(default))),
                    _ => None,
                };
            }
            E::Array(items) => {
                let mut elems = vec![];
                let mut rest = None;
                for (i, x) in items.iter().enumerate() {
                    match &x.kind {
                        E::Spread(r) if i + 1 == items.len() => {
                            rest = Some(self.rest(r)?);
                        }
                        _ if is_hole(x) => {
                            elems.push(pattern_of(ast::PatternKind::Wildcard, x.span))
                        }
                        _ => elems.push(self.nested(x, literal_part(value, Part::Element(i)))?),
                    }
                }
                ast::PatternKind::Array { elems, rest }
            }
            E::Object(props) => {
                let mut fields = vec![];
                let mut rest = None;
                for (i, p) in props.iter().enumerate() {
                    match p {
                        _ if cover_init(p).is_some() => {
                            let (k, default) = cover_init(p)?;
                            let place = expr_of(E::Ident(k.clone()), k.span);
                            fields.push((k.clone(), self.hidden(&place, Some(default))));
                        }
                        ast::ObjectProp::KeyValue(k, v) => {
                            let part = literal_part(value, Part::Property(&k.name));
                            fields.push((k.clone(), self.nested(v, part)?))
                        }
                        ast::ObjectProp::Shorthand(k) => {
                            let place = expr_of(E::Ident(k.clone()), k.span);
                            fields.push((k.clone(), self.hidden(&place, None)));
                        }
                        // `{ [k]: place }`: the parser's computed-key call; a key naming a
                        // variable reads `value[k]` (`literal_patterns`).
                        ast::ObjectProp::Spread(r) if computed_key(r).is_some() => {
                            let (k, v) = computed_key(r)?;
                            let key = match &k.kind {
                                ast::ExprKind::Ident(k) => ident(&format!("[{}]", k.name), k.span),
                                ast::ExprKind::Template { quasis, exprs }
                                    if exprs.is_empty() && quasis.len() == 1 =>
                                {
                                    ident(&quasis[0], k.span)
                                }
                                _ => {
                                    self.bad_keys.push(k.span);
                                    ident(velt_syntax::REPORTED_KEY, k.span)
                                }
                            };
                            fields.push((key, self.nested(v, None)?));
                        }
                        ast::ObjectProp::Spread(r) if i + 1 == props.len() => {
                            rest = Some(self.rest(r)?);
                        }
                        _ => return None,
                    }
                }
                ast::PatternKind::Object { fields, rest }
            }
            _ => return None,
        };
        Some(pattern_of(kind, t.span))
    }

    /// `...r`: a hidden rest variable, assigned to `r` afterwards.
    fn rest(&mut self, r: &ast::Expr) -> Option<ast::Ident> {
        let p = self.pattern(r, None)?;
        match p.kind {
            ast::PatternKind::Ident(id) => Some(id),
            _ => None,
        }
    }
}

/// The error for an assignment to `target` used as a value (`assign_value`): a destructuring
/// assignment's value is not supported (`x = [a, b] = c`), nor one of an element or a computed
/// place.
pub(super) fn value_use_message(target: &ast::Expr) -> &'static str {
    let mut t = target;
    while let ast::ExprKind::Paren(x) = &t.kind {
        t = x;
    }
    match t.kind {
        ast::ExprKind::Array(_) | ast::ExprKind::NumArray(_) | ast::ExprKind::Object(_) => {
            "a destructuring assignment cannot be used as a value yet; assign the value to a variable first (`const v = c; [a, b] = v;`)"
        }
        _ => "an assignment to an element or a computed place cannot be used as a value",
    }
}

/// The key (a variable) and value of a computed-key property `[k]: value`, as the parser gives
/// it (`ast::COMPUTED_KEY_FN`).
fn computed_key(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Expr)> {
    let ast::ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    match (&callee.kind, args.as_slice()) {
        (ast::ExprKind::Ident(f), [k, v]) if f.name == ast::COMPUTED_KEY_FN => Some((k, v)),
        _ => None,
    }
}

/// Is `x` a hole of an array target (`[a, , b]`)?
fn is_hole(x: &ast::Expr) -> bool {
    matches!(&x.kind, ast::ExprKind::Ident(i) if i.name == velt_syntax::ARRAY_HOLE)
}

fn ident(name: &str, span: Span) -> ast::Ident {
    ast::Ident {
        name: name.into(),
        span,
    }
}

fn pattern_of(kind: ast::PatternKind, span: Span) -> ast::Pattern {
    ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

fn expr_of(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// `place = value;`.
fn assign_stmt(place: &ast::Expr, value: ast::Expr) -> ast::Stmt {
    let at = place.span;
    let assign = ast::ExprKind::Assign {
        op: None,
        target: Box::new(place.clone()),
        value: Box::new(value),
    };
    ast::Stmt {
        kind: ast::StmtKind::Expr(expr_of(assign, at)),
        span: at,
    }
}

/// `const pattern = value`.
fn const_decl(pattern: ast::Pattern, value: ast::Expr, span: Span) -> ast::Stmt {
    ast::Stmt {
        kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern,
            ty: None,
            init: Some(value),
            span,
            c_const: false,
            c_global: None,
        })),
        span,
    }
}

/// `pattern` as one pattern for each part it reads, in order; the rest's last. One of an element
/// without a default comes with its index, which is read alone. An array pattern is left whole
/// unless `indexed`.
fn in_turn(pattern: ast::Pattern, indexed: bool) -> Vec<(ast::Pattern, Option<usize>)> {
    use ast::PatternKind as P;
    let span = pattern.span;
    let hole = |at: Span| pattern_of(P::Wildcard, at);
    let mut out = vec![];
    match pattern.kind {
        P::Object { fields, rest } => {
            let named = fields.iter().map(|(k, p)| (k.clone(), hole(p.span)));
            let all: Vec<_> = named.collect();
            for field in fields {
                let kind = P::Object {
                    fields: vec![field],
                    rest: None,
                };
                out.push((pattern_of(kind, span), None));
            }
            if rest.is_some() {
                out.push((pattern_of(P::Object { fields: all, rest }, span), None));
            }
        }
        P::Array { elems, rest } if indexed => {
            let holes: Vec<_> = elems.iter().map(|p| hole(p.span)).collect();
            for (i, p) in elems.into_iter().enumerate() {
                match p.kind {
                    P::Wildcard => {}
                    P::Default { .. } => {
                        let mut elems = holes[..i].to_vec();
                        elems.push(p);
                        out.push((pattern_of(P::Array { elems, rest: None }, span), None));
                    }
                    _ => out.push((p, Some(i))),
                }
            }
            if rest.is_some() {
                out.push((pattern_of(P::Array { elems: holes, rest }, span), None));
            }
        }
        kind => out.push((pattern_of(kind, span), None)),
    }
    out
}

/// `source[i]`.
fn element_of(source: ast::Expr, i: usize) -> ast::Expr {
    let span = source.span;
    let index = ast::Lit::Int {
        value: velt_common::U128::new(i as u128),
        suffix: None,
    };
    let kind = ast::ExprKind::Index {
        object: Box::new(source),
        index: Box::new(expr_of(ast::ExprKind::Lit(index), span)),
        optional: false,
        more: vec![],
    };
    expr_of(kind, span)
}

/// `source.key`, for a key that is a name.
fn member_of(source: &ast::Expr, key: &ast::Ident) -> Option<ast::Expr> {
    let named = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if !key.name.chars().all(named) || key.name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let kind = ast::ExprKind::Member {
        object: Box::new(source.clone()),
        prop: key.clone(),
        optional: false,
    };
    Some(expr_of(kind, source.span))
}

/// The variables `p` declares.
fn pattern_names(p: &ast::Pattern) -> Vec<&str> {
    use ast::PatternKind as P;
    let (parts, rest): (Vec<&ast::Pattern>, _) = match &p.kind {
        P::Ident(id) => return vec![&id.name],
        P::Wildcard => return vec![],
        P::Object { fields, rest } => (fields.iter().map(|(_, p)| p).collect(), rest),
        P::Array { elems, rest } => (elems.iter().collect(), rest),
        P::Default { pattern, .. } => return pattern_names(pattern),
    };
    let names = parts.into_iter().flat_map(pattern_names);
    names.chain(rest.iter().map(|r| &*r.name)).collect()
}

impl FnCx<'_, '_> {
    /// `target = value` with an array or object literal as the target (module docs); `None`
    /// for any other target.
    pub(super) fn pattern_assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let mut inner = target;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if op.is_some()
            || !matches!(
                inner.kind,
                ast::ExprKind::Array(_) | ast::ExprKind::NumArray(_) | ast::ExprKind::Object(_)
            )
        {
            return None;
        }
        let mut split = Split {
            steps: vec![],
            at: span.lo,
            bad_keys: vec![],
        };
        let pattern = match split.pattern(inner, Some(value)) {
            Some(p) => p,
            None => {
                self.cx.error(
                    Diagnostic::error("this destructuring assignment target is not supported", target.span)
                        .with_note("assign to variables, fields or elements, with defaults and a last `...rest`"),
                );
                self.expr(value, None, crate::body::Want::Borrow);
                return Some(self.error_expr(span));
            }
        };
        for k in &split.bad_keys {
            self.cx.err(
                "a computed key in a destructuring target must be a name (`[k]`), a string or a number; store the key in a variable first (`const k = f(); ({ [k]: v } = o);`)",
                *k,
            );
        }
        let mut out = vec![];
        self.push_scope();
        if !is_literal(value) && reads_after_write(inner) {
            self.assign_in_turn(pattern, &split, value, span, &mut out);
        } else {
            self.assign_steps(pattern, value.clone(), &split.steps, span, &mut out);
        }
        self.pop_scope();
        let block = hir::Block {
            stmts: out,
            value: None,
            span,
        };
        Some(self.mk(H::Block(block), self.cx.ty.unit, span))
    }

    /// `pattern = value` with each part of the value read when its turn comes (module docs). An
    /// array pattern takes only an array, a typed one, a tuple or an `any` apart so:
    /// what else can be iterated is read
    /// by one iterator.
    fn assign_in_turn(
        &mut self,
        pattern: ast::Pattern,
        split: &Split,
        value: &ast::Expr,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let name = format!("<destructured {}>", split.at);
        let whole = pattern_of(
            ast::PatternKind::Ident(ident(&name, value.span)),
            value.span,
        );
        self.stmt(&const_decl(whole, value.clone(), span), out);
        let source = expr_of(ast::ExprKind::Ident(ident(&name, value.span)), value.span);
        let of = self.lookup_local(&name, value.span);
        let of = of.map(|l| self.f.locals[l.0 as usize].ty);
        let indexed = of.is_some_and(|t| {
            self.cx.ty.array_elem(t).is_some()
                || self.typed_array_receiver(t)
                || matches!(self.cx.ty.kind(t), hir::TyKind::Tuple(_))
        });
        // An `any` is read by index too, unless it may hold a generator (`any_take.rs`).
        let array = matches!(pattern.kind, ast::PatternKind::Array { .. });
        let any = array && of.is_some_and(|t| self.cx.dynamic(t).is_some());
        let indexed = indexed || any && self.any_read_by_index();
        let object = of.is_some_and(|t| self.object_members(t).is_some());
        for (one, index) in in_turn(pattern, indexed) {
            let part = match index {
                Some(i) => element_of(source.clone(), i),
                None => source.clone(),
            };
            let names = pattern_names(&one);
            let steps = split.steps.iter().filter(|s| names.contains(&&*s.name));
            let steps: Vec<Step> = steps.cloned().collect();
            // One place given one part as it is: no variable between them.
            if let [Step {
                place,
                default: None,
                ..
            }] = steps.as_slice()
            {
                let read = match &one.kind {
                    ast::PatternKind::Ident(_) if index.is_some() => Some(part.clone()),
                    ast::PatternKind::Object { fields, rest: None } if object => {
                        match fields.as_slice() {
                            [(k, p)] if matches!(p.kind, ast::PatternKind::Ident(_)) => {
                                member_of(&part, k)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(read) = read {
                    self.stmt(&assign_stmt(place, read), out);
                    continue;
                }
            }
            self.assign_steps(one, part, &steps, span, out);
        }
    }

    /// Declares the hidden variables of `pattern` from `value` and assigns the places of `steps`,
    /// which they are for, in order (module docs).
    fn assign_steps(
        &mut self,
        pattern: ast::Pattern,
        value: ast::Expr,
        steps: &[Step],
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        // A pattern taking a generator held as `any` apart assigns each place in its turn
        // (`any_take.rs`), leaving its hidden variable undeclared, so it is skipped below.
        for s in steps {
            let place = (s.place.clone(), s.default.clone());
            self.f.any_places.insert(s.name.clone(), place);
        }
        self.stmt(&const_decl(pattern, value, span), out);
        for s in steps {
            self.f.any_places.remove(&s.name);
        }
        for step in steps {
            // The pattern did not take the value apart (reported): nothing to assign.
            if !self.declares_here(&step.name) {
                continue;
            }
            let at = step.place.span;
            let mut read = expr_of(ast::ExprKind::Ident(ident(&step.name, at)), at);
            // A default where the value is never `undefined` (a tuple's element, a field that is
            // not optional) never applies, as in a declaration. A group of a match or an `s[i]` is a
            // `string` that may be missing.
            let default = step.default.as_ref().filter(|_| {
                let l = self.lookup_local(&step.name, at);
                l.is_some_and(|l| {
                    let t = self.f.locals[l.0 as usize].ty;
                    self.f.may_be_undefined(l)
                        || self.cx.dynamic(t).is_some()
                        || self.cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined())
                })
            });
            if let Some(d) = default {
                let callee = ast::ExprKind::Ident(ident(crate::body::UNDEFINED_OR, at));
                read = expr_of(
                    ast::ExprKind::Call {
                        callee: Box::new(expr_of(callee, at)),
                        type_args: vec![],
                        args: vec![read, d.clone()],
                        optional: false,
                    },
                    at,
                );
            }
            self.stmt(&assign_stmt(&step.place, read), out);
        }
    }

    /// `{ a = 1 }` outside an assignment pattern (module docs): TypeScript's TS1312. The
    /// properties with each such one as `a: <error>`, so nothing more is reported for it; `None`
    /// when there is none.
    pub(super) fn reject_cover_inits(
        &mut self,
        props: &[ast::ObjectProp],
    ) -> Option<Vec<ast::ObjectProp>> {
        if !props.iter().any(|p| cover_init(p).is_some()) {
            return None;
        }
        let mut out = vec![];
        for p in props {
            match cover_init(p) {
                Some((k, _)) => {
                    self.cx.err(
                        "`=` after a shorthand property is only allowed in a destructuring assignment (`({ a = 1 } = o)`); did you mean `:`? (TypeScript's TS1312)",
                        k.span,
                    );
                    let err = expr_of(ast::ExprKind::Ident(ident(REPORTED, k.span)), k.span);
                    out.push(ast::ObjectProp::KeyValue(k.clone(), err));
                }
                None => out.push(p.clone()),
            }
        }
        Some(out)
    }
}

/// The name of an expression already reported, checked as an error without a message (no
/// source can write it).
pub(crate) const REPORTED: &str = "#reported";
