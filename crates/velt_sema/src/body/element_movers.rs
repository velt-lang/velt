//! Which functions of the program may put another element at an index of an array they are given,
//! or another array in a field: the ones a call hands an array over to (`moved_elements`), so that
//! an element tested before the call is only checked again after it where that is needed.
//!
//! The answer is by name, from the source alone, before any type is known: a function, a method or
//! a variable holding a function may move elements when its code does (`xs.shift()`, `xs[0] = v`,
//! `o.xs = ys`), waits, makes an object of the program, runs a function it is given or one that
//! isn't the program's (but for std's below), or names one of the program's that may. Functions
//! that share a name share the answer, and a name that also stands for something else (a
//! parameter, a field) may be any function when it is called.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

/// Std's methods that run no code of the program and write no element.
const QUIET: &[&str] = &[
    "add",
    "at",
    "charAt",
    "charCodeAt",
    "codePointAt",
    "concat",
    "endsWith",
    "entries",
    "get",
    "has",
    "includes",
    "indexOf",
    "join",
    "keys",
    "lastIndexOf",
    "padEnd",
    "padStart",
    "push",
    "repeat",
    "slice",
    "split",
    "startsWith",
    "substring",
    "toFixed",
    "toLowerCase",
    "toUpperCase",
    "trim",
    "trimEnd",
    "trimStart",
    "values",
];

/// Those that run the function they are given, and nothing else of the program.
const CALLING: &[&str] = &[
    "every",
    "filter",
    "find",
    "findIndex",
    "flatMap",
    "forEach",
    "map",
    "reduce",
    "some",
];

/// Std's objects whose methods do neither.
const OBJECTS: &[&str] = &["Math", "Number", "String", "console"];

/// Methods that run without being named: where a value is converted or written.
const UNNAMED: &[&str] = &["toJSON", "toString", "valueOf"];

/// The functions that may move elements ([module docs](self)), by name.
#[derive(Clone, Default)]
pub(crate) struct Movers {
    /// The names of the program's functions, and whether each may.
    fns: FxHashMap<String, bool>,
    /// The names that also stand for something else.
    other: FxHashSet<String>,
    /// Code that no name shows may run anywhere: a proxy, a conversion that moves elements.
    any: bool,
}

impl Movers {
    /// May a call of `callee` move elements?
    pub(crate) fn may_move(&self, callee: &ast::Expr) -> bool {
        let name = match &callee.kind {
            E::Ident(id) => &id.name,
            E::Member { prop, .. } => &prop.name,
            E::Paren(x) | E::NonNull(x) => return self.may_move(x),
            _ => return true,
        };
        self.any || self.other.contains(name) || self.fns.get(name).copied().unwrap_or(true)
    }

    fn of(cx: &Ctx) -> Self {
        let mut names = Names::default();
        for (m, scope) in cx.modules.iter().zip(&cx.scopes) {
            if !scope.is_std {
                visit::walk_module(&m.ast, &mut names);
            }
        }
        let Names { fns, other, proxy } = names;
        let mut may: FxHashSet<&str> = FxHashSet::default();
        let mut users: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
        for (name, code) in &fns {
            let unknown = |n: &&str| other.contains(*n) || !fns.contains_key(*n);
            let std = |n: &&str| !other.contains(*n) && cx.prelude.contains_key(*n);
            let quiet = |n: &&str| !other.contains(*n) && QUIET.contains(n);
            if code.moves
                || code.plain.iter().any(|n| other.contains(*n))
                || code.called.iter().any(|n| unknown(n) && !std(n))
                || code.methods.iter().any(|n| unknown(n) && !quiet(n))
            {
                may.insert(name);
            }
            for n in code.named.iter().filter(|n| fns.contains_key(**n)) {
                users.entry(n).or_default().push(name);
            }
        }
        let mut next: Vec<&str> = may.iter().copied().collect();
        while let Some(n) = next.pop() {
            let new = users.get(n).into_iter().flatten().filter(|u| may.insert(u));
            next.extend(new.copied());
        }
        // `[Symbol.iterator]`: a loop runs it, and the `next` of what it returns.
        let symbol = |n: &str| !n.chars().all(|c| c.is_alphanumeric() || "_$#".contains(c));
        let iterates = fns.keys().any(|n| symbol(n));
        let any = proxy
            || may
                .iter()
                .any(|n| UNNAMED.contains(n) || symbol(n) || iterates && *n == "next");
        Self {
            fns: fns
                .keys()
                .map(|n| (n.to_string(), may.contains(n)))
                .collect(),
            other: other.into_iter().map(str::to_string).collect(),
            any,
        }
    }
}

impl Ctx<'_> {
    pub(crate) fn element_movers(&self) -> &Movers {
        self.element_movers.get_or_init(|| Movers::of(self))
    }
}

/// What the code of the functions of one name does.
#[derive(Default)]
struct Code<'a> {
    moves: bool,
    /// The names in it: of a variable, or of a member (a getter, a method).
    named: FxHashSet<&'a str>,
    /// The variables it calls, or gives to a method of std that calls them.
    called: FxHashSet<&'a str>,
    /// The methods it calls.
    methods: FxHashSet<&'a str>,
    /// The objects and methods taken for std's by their names.
    plain: FxHashSet<&'a str>,
}

/// The functions of a module, and what its other names are.
#[derive(Default)]
struct Names<'a> {
    fns: FxHashMap<&'a str, Code<'a>>,
    other: FxHashSet<&'a str>,
    proxy: bool,
}

impl<'a> Names<'a> {
    /// `name` stands for the value of `e`.
    fn value(&mut self, name: &'a str, e: &'a ast::Expr) {
        match &e.kind {
            E::Paren(x) => self.value(name, x),
            E::Arrow { .. } => visit::walk_expr(e, self.fns.entry(name).or_default()),
            // What is never called.
            E::Lit(_) | E::Template { .. } | E::Array(_) | E::NumArray(_) | E::New { .. } => {}
            _ => {
                self.other.insert(name);
            }
        }
    }

    fn pattern(&mut self, p: &'a ast::Pattern) {
        use ast::PatternKind as P;
        match &p.kind {
            P::Ident(id) => {
                self.other.insert(&id.name);
            }
            P::Wildcard => {}
            P::Object { fields, rest } => {
                fields.iter().for_each(|(_, p)| self.pattern(p));
                self.other.extend(rest.iter().map(|r| r.name.as_str()));
            }
            P::Array { elems, rest } => {
                elems.iter().for_each(|p| self.pattern(p));
                self.other.extend(rest.iter().map(|r| r.name.as_str()));
            }
            P::Default { pattern, .. } => self.pattern(pattern),
        }
    }

    /// What an assignment to `target` gives another value.
    fn assigned(&mut self, target: &'a ast::Expr) {
        match &target.kind {
            E::Ident(id) => {
                self.other.insert(&id.name);
            }
            E::Member { prop, .. } => {
                self.other.insert(&prop.name);
            }
            E::Paren(x) | E::Spread(x) => self.assigned(x),
            E::Assign { target, .. } => self.assigned(target),
            E::Array(items) => items.iter().for_each(|x| self.assigned(x)),
            E::Object(props) => props.iter().for_each(|p| match p {
                ast::ObjectProp::KeyValue(_, x) | ast::ObjectProp::Spread(x) => self.assigned(x),
                ast::ObjectProp::Shorthand(k) => {
                    self.other.insert(&k.name);
                }
                ast::ObjectProp::Method(_) => {}
            }),
            _ => {}
        }
    }

    fn props(&mut self, props: &'a [ast::ObjectProp]) {
        for p in props {
            if let ast::ObjectProp::KeyValue(k, v) = p {
                self.value(&k.name, v);
            }
        }
    }
}

impl<'a> Visit<'a> for Names<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ast::ItemKind::ExternFn(sig) => {
                self.other.insert(&sig.name.name);
            }
            ast::ItemKind::Struct(t) | ast::ItemKind::Class(t) => {
                self.other.insert(&t.name.name);
                for f in &t.fields {
                    match &f.default {
                        Some(e) => self.value(&f.name.name, e),
                        None => {
                            self.other.insert(&f.name.name);
                        }
                    }
                }
            }
            ast::ItemKind::Import(i) => {
                let names = i.names.iter().filter_map(|n| n.alias.as_ref());
                (self.other).extend(names.map(|a| a.name.as_str()));
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        let code = self.fns.entry(&sig.name.name).or_default();
        for p in &sig.params {
            p.default.iter().for_each(|e| visit::walk_expr(e, code));
            p.pattern.iter().for_each(|p| visit::walk_pattern(p, code));
        }
        visit::walk_block(body, code);
        for p in &sig.params {
            self.other.insert(&p.name.name);
            p.pattern.iter().for_each(|p| self.pattern(p));
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::ForOf { pattern, .. } => self.pattern(pattern),
            ast::StmtKind::Try {
                catch: Some((Some(p), _)),
                ..
            } => self.pattern(p),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        match (&v.pattern.kind, &v.init) {
            (ast::PatternKind::Ident(id), Some(e)) => self.value(&id.name, e),
            _ => self.pattern(&v.pattern),
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(id) => self.proxy |= id.name == "Proxy",
            E::New { class, .. } => {
                self.proxy |= matches!(&class.kind, ast::TypeExprKind::Named { path, .. }
                    if path.last().is_some_and(|n| n.name == "Proxy"));
            }
            E::Arrow { params, .. } => {
                for p in params {
                    self.other.insert(&p.name.name);
                    p.pattern.iter().for_each(|p| self.pattern(p));
                }
            }
            E::Assign { target, .. } => self.assigned(target),
            E::Object(props) | E::StructLit { props, .. } => self.props(props),
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for Code<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(id) => {
                self.named.insert(&id.name);
            }
            E::Member { prop, .. } => {
                self.named.insert(&prop.name);
            }
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(k) = p {
                        self.named.insert(&k.name);
                    }
                }
            }
            E::Arrow { params, .. } => {
                for p in params {
                    p.default.iter().for_each(|e| visit::walk_expr(e, self));
                    p.pattern.iter().for_each(|p| visit::walk_pattern(p, self));
                }
            }
            E::Call { callee, args, .. } => self.call(callee, args),
            // An object of std's, whose constructor writes to none it is given.
            E::New { class, .. } => match &class.kind {
                ast::TypeExprKind::Named { path, .. } if path.len() == 1 => {
                    self.called.insert(&path[0].name);
                }
                _ => self.moves = true,
            },
            // A number or a string goes on as one; anything else may be an array.
            E::Assign { op, target, .. } => {
                self.moves |= super::moved_elements::writes_element(target)
                    || op.is_none() && !matches!(target.kind, E::Ident(_));
            }
            E::Update { target, .. } => {
                self.moves |= super::moved_elements::writes_element(target);
            }
            E::Await(_)
            | E::Yield { .. }
            | E::Jsx(_)
            | E::Unsafe(_)
            | E::Unary {
                op: ast::UnaryOp::Delete,
                ..
            } => self.moves = true,
            _ => {}
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::Unsafe(_) => self.moves = true,
            ast::StmtKind::ForOf {
                pattern, is_await, ..
            } => {
                self.moves |= is_await;
                visit::walk_pattern(pattern, self);
            }
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        visit::walk_pattern(&v.pattern, self);
    }
}

impl<'a> Code<'a> {
    fn call(&mut self, callee: &'a ast::Expr, args: &'a [ast::Expr]) {
        match &callee.kind {
            E::Paren(x) | E::NonNull(x) => self.call(x, args),
            E::Ident(id) => {
                self.called.insert(&id.name);
            }
            E::Member { object, prop, .. } => {
                let of = match &object.kind {
                    E::Ident(o) if OBJECTS.contains(&o.name.as_str()) => Some(o.name.as_str()),
                    _ => None,
                };
                let name = prop.name.as_str();
                self.moves |= super::moved_elements::MOVES.contains(&name);
                match of {
                    Some(o) => {
                        self.plain.insert(o);
                    }
                    None if CALLING.contains(&name) => {
                        self.plain.insert(name);
                        match args.first().map(|a| &a.kind) {
                            Some(E::Arrow { .. }) => {}
                            Some(E::Ident(f)) => {
                                self.called.insert(&f.name);
                            }
                            _ => self.moves = true,
                        }
                    }
                    None => {
                        self.methods.insert(name);
                    }
                }
            }
            _ => self.moves = true,
        }
    }
}
