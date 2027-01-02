//! Where the `f32`s that an error is about come from (`super`): of the places a check
//! noted (`body/number_reads.rs`), those whose value reaches the place of the error. For
//! `v.push(1)` with `const v = xs.map((e) => [e, n])` that is the array literal, and no other of
//! the program.
//!
//! It follows the syntax tree back from the error: a variable to what it is declared with (by
//! scope, so that a `v` of another function is not taken), a function to what it returns, a call
//! to its receiver and arguments, a callback's parameter to what the call is made on. A written
//! type ends it: a value given to one has that type. What this can't see, a second walk finds by
//! the names of members too ([`Reach::Members`]), which may take more than it has to.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E, StmtKind as S};
use velt_syntax::visit::{self, Visit};

use crate::body::expr::member::is_as_const;
use crate::ctx::Ctx;

/// How far the walk goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// Along variables, functions and expressions.
    Variables,
    /// Along the names of members too: from `o.a` to what any `a` is given.
    Members,
}

/// What a variable or a member is given.
#[derive(Clone, Copy)]
enum Given<'a> {
    Expr(&'a ast::Expr),
    /// The function with this body.
    Function {
        body: Span,
        generic: bool,
    },
    /// A value of this written type, which ends the walk.
    Typed(&'a ast::TypeExpr),
}

/// A variable, a parameter or a function by its name.
struct Declared<'a> {
    at: Span,
    /// Where it is in scope.
    part: Span,
    given: Vec<Given<'a>>,
}

/// An error, the smallest expression around it, and those around that which give it the type
/// expected there: array literals and `?:`s, up to the smallest call or assignment.
struct Error<'a> {
    at: Span,
    expr: Option<&'a ast::Expr>,
    around: Vec<&'a ast::Expr>,
    /// Those around that call: what it is an argument of.
    outer: Vec<&'a ast::Expr>,
}

#[derive(Default)]
struct Program<'a> {
    names: FxHashMap<&'a str, Vec<Declared<'a>>>,
    /// What the members of each name are given, and where.
    members: FxHashMap<&'a str, Vec<(Span, Given<'a>)>>,
    /// The classes and object literals: what a `this` in one is.
    objects: Vec<Span>,
    /// What the type aliases of each name stand for.
    aliases: FxHashMap<&'a str, Vec<&'a ast::TypeExpr>>,
    /// `b` of `import { a as b }`: `a`.
    imported: FxHashMap<&'a str, &'a str>,
    /// The blocks and the statements that declare names of their own.
    scopes: Vec<Span>,
    /// The bodies of the functions, and what each returns or yields.
    bodies: Vec<Span>,
    returned: Vec<&'a ast::Expr>,
    returns: FxHashMap<Span, Vec<&'a ast::Expr>>,
    /// The callbacks whose parameters their call declared.
    callbacks: FxHashSet<Span>,
    errors: Vec<Error<'a>>,
}

/// Those of `places` whose value reaches one of the `errors`.
pub(super) fn sources(cx: &Ctx, errors: &[Span], places: &[Span], reach: Reach) -> Vec<Span> {
    if places.is_empty() || errors.is_empty() {
        return vec![];
    }
    let error = |&at: &Span| Error {
        at,
        expr: None,
        around: vec![],
        outer: vec![],
    };
    let mut p = Program {
        errors: errors.iter().map(error).collect(),
        ..Program::default()
    };
    p.errors.sort_by_key(|e| starts(e.at));
    for m in cx.modules.iter().filter(|m| !m.is_std) {
        visit::walk_module(&m.ast, &mut p);
    }
    p.place_names();
    let mut walk = Walk {
        p: &p,
        reach,
        places: places.iter().copied().collect(),
        found: vec![],
        seen: FxHashSet::default(),
        entered: FxHashSet::default(),
        todo: vec![],
    };
    let body = |e: &ast::Expr| enclosing(&p.bodies, &[e.span])[0];
    for (expr, e) in (p.errors.iter()).filter_map(|e| Some((e.expr?, e))) {
        walk.todo.push(expr);
        // Not the call that the function with the error in it is passed to.
        let own = e.around.iter().filter(|x| body(x) == body(expr));
        walk.todo.extend(own);
        // But where the function gives what the error is about, what takes that call's result:
        // `xs.concat(ns.map((v) => v * 2))`.
        if e.around.first().is_some_and(|c| p.gives_back(c, expr)) {
            walk.todo.extend(&e.outer);
        }
    }
    walk.run();
    walk.found
}

fn starts(s: Span) -> (u32, u32) {
    (s.file.0, s.lo)
}

fn inside(s: Span, of: Span) -> bool {
    s.file == of.file && of.lo <= s.lo && s.hi <= of.hi
}

/// The file `s` is in: where what a module declares is in scope.
fn whole(s: Span) -> Span {
    Span {
        lo: 0,
        hi: u32::MAX,
        ..s
    }
}

/// For each of `at` the smallest of `parts` around it. The parts are parts of a syntax tree: two
/// are apart, or one is in the other.
fn enclosing(parts: &[Span], at: &[Span]) -> Vec<Option<Span>> {
    let mut parts = parts.to_vec();
    parts.sort_by_key(|s| (starts(*s), std::cmp::Reverse(s.hi)));
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by_key(|&i| starts(at[i]));
    let mut out = vec![None; at.len()];
    let (mut next, mut around) = (0, Vec::<Span>::new());
    for i in order {
        while next < parts.len() && starts(parts[next]) <= starts(at[i]) {
            let ended = |s: &Span| !inside(parts[next], *s);
            while around.last().is_some_and(ended) {
                around.pop();
            }
            around.push(parts[next]);
            next += 1;
        }
        out[i] = around.iter().rev().find(|s| inside(at[i], **s)).copied();
    }
    out
}

impl<'a> Program<'a> {
    fn declare(&mut self, name: &'a ast::Ident, part: Option<Span>, given: Vec<Given<'a>>) {
        let all = self.names.entry(&name.name).or_default();
        all.push(Declared {
            at: name.span,
            part: part.unwrap_or(whole(name.span)),
            given,
        });
    }

    /// Declares the names of `p`, each given `given`.
    fn declare_pattern(&mut self, p: &'a ast::Pattern, part: Option<Span>, given: &[Given<'a>]) {
        use ast::PatternKind as P;
        let rest = |s: &mut Self, r: &'a Option<ast::Ident>| {
            r.iter().for_each(|n| s.declare(n, part, given.to_vec()));
        };
        match &p.kind {
            P::Ident(n) => self.declare(n, part, given.to_vec()),
            P::Wildcard => {}
            P::Object { fields, rest: r } => {
                (fields.iter()).for_each(|(_, p)| self.declare_pattern(p, part, given));
                rest(self, r);
            }
            P::Array { elems, rest: r } => {
                (elems.iter()).for_each(|p| self.declare_pattern(p, part, given));
                rest(self, r);
            }
            P::Default { pattern, value } => {
                let given = [given, &[Given::Expr(value)]].concat();
                self.declare_pattern(pattern, part, &given);
            }
        }
    }

    /// Declares the parameters of the arrow function at `part`, those without a written type
    /// given `from`.
    fn arrow_params(&mut self, params: &'a [ast::ArrowParam], part: Span, from: &[Given<'a>]) {
        for p in params {
            let mut given = match &p.ty {
                Some(t) => vec![Given::Typed(t)],
                None => from.to_vec(),
            };
            given.extend(
                p.default
                    .iter()
                    .filter(|_| p.ty.is_none())
                    .map(|e| Given::Expr(e)),
            );
            match &p.pattern {
                Some(pat) => self.declare_pattern(pat, Some(part), &given),
                None => self.declare(&p.name, Some(part), given),
            }
        }
    }

    /// Once all is walked: where each name declared in a block is in scope, and whose each
    /// `return` is.
    fn place_names(&mut self) {
        let mut all: Vec<&mut Declared> = (self.names.values_mut().flatten())
            .filter(|d| d.part == whole(d.at))
            .collect();
        let at: Vec<Span> = all.iter().map(|d| d.at).collect();
        for (d, part) in all.iter_mut().zip(enclosing(&self.scopes, &at)) {
            d.part = part.unwrap_or(d.part);
        }
        let at: Vec<Span> = self.returned.iter().map(|e| e.span).collect();
        for (e, body) in self.returned.iter().zip(enclosing(&self.bodies, &at)) {
            self.returns
                .entry(body.unwrap_or(e.span))
                .or_default()
                .push(e);
        }
    }

    /// Does a function passed to `call` give `part`, or what it is in? One passed by its name is
    /// `part` itself.
    fn gives_back(&self, call: &ast::Expr, part: &ast::Expr) -> bool {
        let (E::Call { args, .. } | E::New { args, .. }) = &call.kind else {
            return false;
        };
        args.iter().any(|a| match &a.kind {
            E::Arrow { body, .. } => match body {
                ast::ArrowBody::Expr(x) => inside(part.span, x.span),
                ast::ArrowBody::Block(b) => (self.returns.get(&b.span).into_iter().flatten())
                    .any(|x| inside(part.span, x.span)),
            },
            E::Ident(n) => {
                let given = || self.given(n).iter().any(|g| self.is_function(g));
                a.span == part.span && (self.is_built_in(a) || given())
            }
            E::Member { prop, .. } => {
                let mut all = (self.members.get(prop.name.as_str()).into_iter()).flatten();
                a.span == part.span
                    && (self.is_built_in(a) || all.any(|(_, g)| self.is_function(g)))
            }
            _ => false,
        })
    }

    fn is_function(&self, given: &Given) -> bool {
        match given {
            Given::Function { .. } => true,
            Given::Expr(e) => matches!(e.kind, E::Arrow { .. } | E::Function(_)),
            Given::Typed(t) => self.is_function_type(t, 0),
        }
    }

    /// Is `t` a function type, one or `null`, or an alias of one? An alias of itself ends at
    /// `depth`.
    fn is_function_type(&self, t: &ast::TypeExpr, depth: u32) -> bool {
        use ast::TypeExprKind as T;
        match &t.kind {
            T::Function { .. } | T::GenericFunction { .. } | T::Callable { .. } => true,
            T::Union(all) if depth < 8 => all.iter().any(|t| self.is_function_type(t, depth + 1)),
            T::Named { path, .. } if depth < 8 => {
                let name = path.last().map_or("", |n| n.name.as_str());
                let name = self.imported.get(name).copied().unwrap_or(name);
                (self.aliases.get(name).into_iter().flatten())
                    .any(|t| self.is_function_type(t, depth + 1))
            }
            _ => false,
        }
    }

    /// Is `e` a function that numbers are given to by its name and that no program declares:
    /// `Number`, `Math.sqrt`?
    fn is_built_in(&self, e: &ast::Expr) -> bool {
        let own = |n: &str| self.names.contains_key(n) || self.imported.contains_key(n);
        match &e.kind {
            E::Ident(n) => {
                let known = ["Number", "String", "Boolean", "parseFloat", "parseInt"];
                known.contains(&n.name.as_str()) && !own(&n.name)
            }
            // `Math.PI` is a number.
            E::Member { object, prop, .. } => match &object.kind {
                E::Ident(n) => {
                    matches!(n.name.as_str(), "Math" | "Number")
                        && prop.name.starts_with(|c: char| c.is_ascii_lowercase())
                        && !own(&n.name)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// What `name` is given: the innermost declaration in scope there, else, of a name imported,
    /// a module's.
    fn given(&self, name: &ast::Ident) -> &[Given<'a>] {
        let all = |n: &str| self.names.get(n).map_or(&[][..], Vec::as_slice);
        let own = all(&name.name).iter().filter(|d| inside(name.span, d.part));
        let own = own.min_by_key(|d| d.part.hi - d.part.lo);
        let from = || {
            let from = self.imported.get(name.name.as_str())?;
            all(from).iter().find(|d| d.part == whole(d.at))
        };
        own.or_else(from).map_or(&[], |d| &d.given)
    }
}

fn function(sig: &ast::FnSig, body: &ast::Block) -> Given<'static> {
    Given::Function {
        body: body.span,
        generic: !sig.generics.is_empty(),
    }
}

impl<'a> Visit<'a> for Program<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ast::ItemKind::Class(c) | ast::ItemKind::Struct(c) => {
                self.objects.push(item.span);
                for f in &c.fields {
                    let given = f.default.iter().map(|d| (f.name.span, Given::Expr(d)));
                    self.members.entry(&f.name.name).or_default().extend(given);
                }
            }
            ast::ItemKind::Function(f) => {
                self.declare(&f.sig.name, None, vec![function(&f.sig, &f.body)]);
            }
            ast::ItemKind::TypeAlias(t) => {
                self.aliases.entry(&t.name.name).or_default().push(&t.ty);
            }
            ast::ItemKind::Import(i) => {
                for n in &i.names {
                    let own = n.alias.as_ref().unwrap_or(&n.name);
                    self.imported.insert(&own.name, &n.name.name);
                }
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        let own = self.members.entry(&sig.name.name).or_default();
        own.push((body.span, function(sig, body)));
        // The parameters' types are written.
        let lo = sig.params.first().map_or(body.span.lo, |p| p.span.lo);
        let part = Some(Span { lo, ..body.span });
        for p in &sig.params {
            match &p.pattern {
                Some(pat) => self.declare_pattern(pat, part, &[]),
                None => self.declare(&p.name, part, vec![Given::Typed(&p.ty)]),
            }
        }
        self.scopes.push(body.span);
        self.bodies.push(body.span);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            S::Return(Some(e)) => self.returned.push(e),
            S::ForOf {
                pattern,
                iter,
                body,
                ..
            } => {
                self.declare_pattern(pattern, Some(s.span), &[Given::Expr(iter)]);
                self.scopes.push(body.span);
            }
            S::Block(_) | S::Unsafe(_) | S::Switch { .. } => self.scopes.push(s.span),
            S::For { body, .. } => self.scopes.extend([s.span, body.span]),
            S::If { then: b, .. } | S::While { body: b, .. } | S::DoWhile { body: b, .. } => {
                self.scopes.push(b.span);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                let blocks = catch.iter().map(|(_, b)| b).chain(finally.as_deref());
                self.scopes.push(body.span);
                self.scopes.extend(blocks.map(|b| b.span));
            }
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        let given: Vec<Given> = match &v.ty {
            Some(t) => vec![Given::Typed(t)],
            None => v.init.iter().map(Given::Expr).collect(),
        };
        self.declare_pattern(&v.pattern, None, &given);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        let from = (self.errors).partition_point(|x| starts(x.at) < starts(e.span));
        let to = (self.errors).partition_point(|x| starts(x.at) <= (e.span.file.0, e.span.hi));
        for x in self.errors[from..to]
            .iter_mut()
            .filter(|x| inside(x.at, e.span))
        {
            // A smaller one comes later.
            x.expr = Some(e);
            match e.kind {
                _ if x.at == e.span => {}
                E::Call { .. } | E::New { .. } | E::Assign { .. } => {
                    x.outer = std::mem::replace(&mut x.around, vec![e]);
                }
                E::Array(_) | E::Cond { .. } => x.around.push(e),
                _ => {}
            }
        }
        match &e.kind {
            E::Object(props) | E::StructLit { props, .. } => {
                self.objects.push(e.span);
                for p in props {
                    if let ast::ObjectProp::KeyValue(n, x) = p {
                        let own = self.members.entry(&n.name).or_default();
                        own.push((n.span, Given::Expr(x)));
                    }
                }
            }
            E::Arrow { params, body, .. } => {
                if !self.callbacks.contains(&e.span) {
                    self.arrow_params(params, e.span, &[]);
                }
                if let ast::ArrowBody::Block(b) = body {
                    self.scopes.push(b.span);
                    self.bodies.push(b.span);
                }
            }
            E::Yield { arg: Some(x), .. } => self.returned.push(x),
            E::Call { callee, args, .. } => {
                for a in args {
                    if let E::Arrow { params, .. } = &a.kind {
                        let beside = args.iter().filter(|x| x.span != a.span);
                        let from = beside.chain([callee.as_ref()]).map(Given::Expr);
                        self.arrow_params(params, a.span, &from.collect::<Vec<_>>());
                        self.callbacks.insert(a.span);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The walk back from the errors.
struct Walk<'p, 'a> {
    p: &'p Program<'a>,
    reach: Reach,
    places: FxHashSet<Span>,
    found: Vec<Span>,
    /// The expressions (by address: `(x)` and `x` may share a place) and function bodies taken
    /// already.
    seen: FxHashSet<*const ast::Expr>,
    entered: FxHashSet<Span>,
    /// Those whose value reaches an error.
    todo: Vec<&'a ast::Expr>,
}

impl<'a> Walk<'_, 'a> {
    fn run(&mut self) {
        while let Some(e) = self.todo.pop() {
            if !self.seen.insert(e) {
                continue;
            }
            if self.places.remove(&e.span) {
                self.found.push(e.span);
            }
            self.expr(e);
        }
    }

    fn take(&mut self, all: &[Given<'a>]) {
        for g in all {
            match g {
                Given::Expr(e) => self.todo.push(e),
                Given::Function { body, .. } => self.returned(*body),
                Given::Typed(_) => {}
            }
        }
    }

    fn returned(&mut self, body: Span) {
        if self.entered.insert(body) {
            self.todo
                .extend(self.p.returns.get(&body).into_iter().flatten());
        }
    }

    /// Takes what the member `name` of `object` is given: of `this`, in its class or object
    /// literal; of anything else, by the name alone.
    fn member(&mut self, object: &ast::Expr, name: &ast::Ident) {
        let part = match object.kind {
            E::This => enclosing(&self.p.objects, &[object.span])[0],
            _ if self.reach == Reach::Members => None,
            _ => return,
        };
        let all = self.p.members.get(name.name.as_str()).into_iter().flatten();
        for (at, given) in all {
            if part.is_none_or(|p| inside(*at, p)) {
                self.take(std::slice::from_ref(given));
            }
        }
    }

    /// The parts of `e` that its type comes from.
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(n) => self.take(self.p.given(n)),
            E::Unary {
                op: ast::UnaryOp::Neg | ast::UnaryOp::Plus,
                expr,
            } => {
                self.todo.push(expr);
            }
            E::Paren(x) | E::NonNull(x) | E::Unsafe(x) | E::Await(x) | E::Spread(x) => {
                self.todo.push(x);
            }
            E::Binary {
                op:
                    B::Add | B::Sub | B::Mul | B::Div | B::Rem | B::Pow | B::And | B::Or | B::Nullish,
                lhs,
                rhs,
            } => self.todo.extend([lhs.as_ref(), rhs]),
            E::Assign { target, value, .. } => self.todo.extend([target.as_ref(), value]),
            E::Cond { then, els, .. } => self.todo.extend([then.as_ref(), els]),
            E::Call { callee, args, .. } => {
                self.todo.push(callee);
                // The type a function has written depends on no argument.
                let fixed = |g: &Given| matches!(g, Given::Function { generic: false, .. });
                let known = match &callee.kind {
                    E::Ident(n) => self.p.given(n).first().is_some_and(fixed),
                    _ => false,
                };
                if !known {
                    self.todo.extend(args);
                }
            }
            E::New { args, .. } | E::Array(args) => self.todo.extend(args),
            E::Comma(xs) => self.todo.extend(xs.last()),
            // `as const` writes no type.
            E::Cast { expr, ty } if is_as_const(ty) => self.todo.push(expr),
            E::Member { object, prop, .. } => {
                self.todo.push(object);
                self.member(object, prop);
            }
            E::Index { object, .. } => self.todo.push(object),
            E::Arrow { body, .. } => match body {
                ast::ArrowBody::Expr(x) => self.todo.push(x),
                ast::ArrowBody::Block(b) => self.returned(b.span),
            },
            E::Function(f) => self.returned(f.body.span),
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(_, x) | ast::ObjectProp::Spread(x) => {
                            self.todo.push(x);
                        }
                        ast::ObjectProp::Shorthand(n) => self.take(self.p.given(n)),
                        ast::ObjectProp::Method(f) => self.returned(f.body.span),
                    }
                }
            }
            _ => {}
        }
    }
}
