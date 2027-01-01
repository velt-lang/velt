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
//!
//! What names don't settle counts as code that may: a member read by a key or by a spread may be
//! any getter ([`ACCESSORS`]), and what is walked (`for (const x of it)`, `[...it]`, `const [a] =
//! it`) any generator of the program ([`WALKED`]).

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;
use crate::SourceModule;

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

/// The methods that a walk runs ([`WALKED`]).
const ITERATORS: &[&str] = &[ast::SYMBOL_ITERATOR, ast::SYMBOL_ASYNC_ITERATOR];

/// Stands for the program's getters and setters among the names.
const ACCESSORS: &str = "<accessors>";

/// Stands for the program's generators and its methods named by a symbol.
const WALKED: &str = "<walked>";

/// What a body asked, whose code goes by the answer.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Question {
    /// [`Movers::may_move`], of a function or method by name.
    Moves(String),
    /// [`Movers::may_replace`].
    Replaces(String, bool),
    /// [`Movers::may_be_accessor`].
    Accessor(String),
}

/// The functions that may move elements ([module docs](self)), by name.
#[derive(Clone, Default)]
pub(crate) struct Movers {
    /// The names of the program's functions, and whether each may.
    fns: FxHashMap<String, bool>,
    /// Those of them that may give a field any other value, also a number, a string or a boolean.
    writers: FxHashSet<String>,
    /// The names that also stand for something else.
    other: FxHashSet<String>,
    /// Code that no name shows may run anywhere: a proxy, a conversion that moves elements.
    any: bool,
    /// The program's getters and setters, by name, each of which may answer anew.
    accessors: FxHashSet<String>,
    /// It also makes them for a key no declaration shows: in an object literal, by
    /// `defineProperty`.
    made_accessors: bool,
    /// The questions so far, which a reload asks again ([`Ctx::same_movers`]).
    asked: RefCell<FxHashSet<Question>>,
    /// How many globals of std there were, which it takes for quiet.
    globals: usize,
    /// Does an edited module say something else of its functions and names ([`Ctx::movers_edited`])?
    edited: bool,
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
        self.ask(Question::Moves(name.clone()))
    }

    /// May a function of the program called `name` put another element at an index or another
    /// object in a field, itself, in the closures in it or by what it calls?
    /// `value`: also a number, a string or a boolean, which clears nothing but may be of another
    /// type than a test saw.
    pub(crate) fn may_replace(&self, name: &str, value: bool) -> bool {
        self.ask(Question::Replaces(name.to_string(), value))
    }

    /// May a member called `name` be a getter of the program?
    pub(crate) fn may_be_accessor(&self, name: &str) -> bool {
        self.ask(Question::Accessor(name.to_string()))
    }

    fn ask(&self, q: Question) -> bool {
        let answer = self.answer(&q);
        self.asked.borrow_mut().insert(q);
        answer
    }

    fn answer(&self, q: &Question) -> bool {
        let moves = |name: &String| self.any || self.fns.get(name).copied().unwrap_or(true);
        match q {
            Question::Moves(name) => moves(name) || self.other.contains(name),
            Question::Replaces(name, value) => moves(name) || *value && self.writers.contains(name),
            Question::Accessor(name) => self.made_accessors || self.accessors.contains(name),
        }
    }

    fn of(cx: &Ctx) -> Self {
        let mut names = Names::default();
        for (m, scope) in cx.modules.iter().zip(&cx.scopes) {
            if !scope.is_std {
                visit::walk_module(&m.ast, &mut names);
            }
        }
        let Names {
            fns,
            other,
            accessors,
            walked,
            proxy,
            made_accessors,
        } = names;
        let mut may: FxHashSet<&str> = FxHashSet::default();
        let mut users: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
        for (name, code) in &fns {
            let unknown = |n: &&str| other.contains(*n) || !fns.contains_key(*n);
            let std = |n: &&str| !other.contains(*n) && cx.prelude.contains_key(*n);
            let quiet = |n: &&str| !other.contains(*n) && QUIET.contains(n);
            if code.moves
                || !code.given.is_subset(&code.own)
                || code.plain.iter().any(|n| other.contains(*n))
                || code.called.iter().any(|n| unknown(n) && !std(n))
                || code.methods.iter().any(|n| unknown(n) && !quiet(n))
            {
                may.insert(name);
            }
            for n in &code.named {
                users.entry(n).or_default().push(name);
            }
        }
        for (group, members) in [(ACCESSORS, &accessors), (WALKED, &walked)] {
            for n in members {
                users.entry(n).or_default().push(group);
            }
        }
        spread(&users, &mut may);
        let mut writers: FxHashSet<&str> = (fns.iter())
            .filter(|(_, code)| code.writes)
            .map(|(name, _)| *name)
            .collect();
        spread(&users, &mut writers);
        // `[Symbol.toPrimitive]`, `[Symbol.dispose]`: nothing names them where they run.
        let symbol = |n: &str| n.starts_with('[') && !ITERATORS.contains(&n);
        let any = proxy || may.iter().any(|n| UNNAMED.contains(n) || symbol(n));
        Self {
            fns: fns
                .keys()
                .map(|n| (n.to_string(), may.contains(n)))
                .collect(),
            writers: writers.into_iter().map(str::to_string).collect(),
            other: other.into_iter().map(str::to_string).collect(),
            any,
            accessors: accessors.into_iter().map(str::to_string).collect(),
            made_accessors,
            asked: RefCell::default(),
            globals: cx.prelude.len(),
            edited: false,
        }
    }
}

/// Adds the names of the code that names one of `may`, whatever the way.
fn spread<'a>(users: &FxHashMap<&'a str, Vec<&'a str>>, may: &mut FxHashSet<&'a str>) {
    let mut next: Vec<&str> = may.iter().copied().collect();
    while let Some(n) = next.pop() {
        let new = users.get(n).into_iter().flatten().filter(|u| may.insert(u));
        next.extend(new.copied());
    }
}

impl Ctx<'_> {
    pub(crate) fn element_movers(&self) -> &Movers {
        self.element_movers.get_or_init(|| Movers::of(self))
    }

    /// A reload puts `new` in the place of `old`. (A save with a file the program didn't have is checked
    /// whole: the driver compares the modules it loads with the kept check's.)
    pub(crate) fn movers_edited(&mut self, old: &SourceModule, new: &SourceModule) {
        if let Some(movers) = self.element_movers.get_mut() {
            movers.edited |= !old.is_std && Names::of(old) != Names::of(new);
        }
    }

    /// Finds them anew, of the source a reload put in place. `false`: a question asked before has another
    /// answer now, and a body the edit leaves alone may have asked it.
    pub(crate) fn same_movers(&mut self) -> bool {
        let Some(was) = self.element_movers.take() else {
            return true;
        };
        if !was.edited && was.globals == self.prelude.len() {
            self.element_movers = was.into();
            return true;
        }
        let asked = was.asked.take();
        if asked.is_empty() {
            return true;
        }
        let now = Movers::of(self);
        let same = asked.iter().all(|q| was.answer(q) == now.answer(q));
        now.asked.replace(asked);
        self.element_movers = now.into();
        same
    }
}

/// What the code of the functions of one name does.
#[derive(Default, PartialEq, Eq)]
struct Code<'a> {
    moves: bool,
    /// Does it give a field or an element a value, of any type?
    writes: bool,
    /// The names in it: of a variable, or of a member (a getter, a method).
    named: FxHashSet<&'a str>,
    /// The variables it calls, or gives to a method of std that calls them.
    called: FxHashSet<&'a str>,
    /// The methods it calls.
    methods: FxHashSet<&'a str>,
    /// The objects and methods taken for std's by their names.
    plain: FxHashSet<&'a str>,
    /// The variables it declares, and those it gives another value.
    own: FxHashSet<&'a str>,
    given: FxHashSet<&'a str>,
}

/// The functions of a module, and what its other names are.
#[derive(Default, PartialEq, Eq)]
struct Names<'a> {
    fns: FxHashMap<&'a str, Code<'a>>,
    other: FxHashSet<&'a str>,
    accessors: FxHashSet<&'a str>,
    walked: FxHashSet<&'a str>,
    proxy: bool,
    made_accessors: bool,
}

impl<'a> Names<'a> {
    fn of(m: &'a SourceModule) -> Self {
        let mut names = Names::default();
        visit::walk_module(&m.ast, &mut names);
        names
    }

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
                for m in t.methods.iter().filter(|m| m.is_getter || m.is_setter) {
                    self.accessors.insert(&m.decl.sig.name.name);
                }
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
            ast::ItemKind::Extend(x) => {
                for m in x.methods.iter().filter(|m| m.is_getter || m.is_setter) {
                    self.accessors.insert(&m.decl.sig.name.name);
                }
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        // `[Symbol.iterator]`, and the `next` of what it gives.
        let name = sig.name.name.as_str();
        if sig.is_generator || name.starts_with('[') || name == "next" {
            self.walked.insert(name);
        }
        let code = self.fns.entry(name).or_default();
        code.params(sig);
        (sig.params.iter().flat_map(|p| &p.default)).for_each(|e| visit::walk_expr(e, code));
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
            E::Ident(id) => {
                self.proxy |= id.name == "Proxy";
                self.made_accessors |= id.name == ast::OBJECT_GET_FN;
            }
            E::Member { prop, .. } => {
                self.made_accessors |= prop.name.starts_with("defineProp");
            }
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
            E::Index { index, .. } if !matches!(index.kind, E::Lit(ast::Lit::Int { .. })) => {
                self.named.insert(ACCESSORS);
            }
            E::Spread(_) => {
                self.named.insert(WALKED);
            }
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::Shorthand(k) => {
                            self.named.insert(&k.name);
                        }
                        ast::ObjectProp::Spread(_) => {
                            self.named.insert(ACCESSORS);
                        }
                        _ => {}
                    }
                }
            }
            E::Arrow { params, .. } => {
                for p in params {
                    self.own.insert(&p.name.name);
                    p.default.iter().for_each(|e| visit::walk_expr(e, self));
                    p.pattern.iter().for_each(|p| self.pattern(p));
                }
            }
            E::Call { callee, args, .. } => self.call(callee, args),
            // An object of std's, whose constructor writes to none it is given.
            E::New { class, .. } => match &class.kind {
                ast::TypeExprKind::Named { path, .. } if path.len() == 1 => {
                    self.called.insert(&path[0].name);
                    // `new Set(it)`
                    self.named.insert(WALKED);
                }
                _ => self.moves = true,
            },
            E::Assign { op, target, value } => self.assign(*op, target, value),
            E::Update { target, .. } => {
                self.writes |= !matches!(target.kind, E::Ident(_));
                self.moves |= super::moved_elements::writes_element(target);
            }
            // The caller runs on until it asks for the next value.
            E::Yield { .. }
            | E::Await(_)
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
                self.named.insert(WALKED);
                self.pattern(pattern);
            }
            ast::StmtKind::Try {
                catch: Some((Some(p), _)),
                ..
            } => self.pattern(p),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.pattern(&v.pattern);
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.params(sig);
    }
}

impl<'a> Code<'a> {
    fn params(&mut self, sig: &'a ast::FnSig) {
        for p in &sig.params {
            self.own.insert(&p.name.name);
            p.pattern.iter().for_each(|p| self.pattern(p));
        }
    }

    /// The variables `p` declares, the members it reads, and its defaults.
    fn pattern(&mut self, p: &'a ast::Pattern) {
        use ast::PatternKind as P;
        match &p.kind {
            P::Ident(id) => {
                self.own.insert(&id.name);
            }
            P::Wildcard => {}
            P::Object { fields, rest } => {
                for (k, p) in fields {
                    self.named.insert(&k.name);
                    self.pattern(p);
                }
                if let Some(r) = rest {
                    self.own.insert(&r.name);
                    self.named.insert(ACCESSORS);
                }
            }
            P::Array { elems, rest } => {
                self.named.insert(WALKED);
                elems.iter().for_each(|p| self.pattern(p));
                self.own.extend(rest.iter().map(|r| r.name.as_str()));
            }
            P::Default { pattern, value } => {
                self.pattern(pattern);
                visit::walk_expr(value, self);
            }
        }
    }

    /// `target op= value`: another element, or another array in a variable declared elsewhere or in
    /// a field. A number, a string or a boolean is none.
    fn assign(&mut self, op: Option<ast::BinaryOp>, target: &'a ast::Expr, value: &'a ast::Expr) {
        use ast::BinaryOp as B;
        self.writes |= !matches!(target.kind, E::Ident(_));
        self.moves |= super::moved_elements::writes_element(target);
        let kept = match op {
            Some(op) => !matches!(op, B::And | B::Or | B::Nullish),
            None => is_plain(value),
        };
        match &target.kind {
            _ if kept => {}
            E::Ident(id) => {
                self.given.insert(&id.name);
            }
            // A member, or a pattern, which reads the members it names.
            _ => self.moves = true,
        }
    }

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

/// Is the value of `e` a number, a string or a boolean, whatever is in it?
fn is_plain(e: &ast::Expr) -> bool {
    use ast::{BinaryOp as B, Lit, UnaryOp as U};
    match &e.kind {
        E::Paren(x) => is_plain(x),
        E::Lit(l) => !matches!(l, Lit::Null | Lit::Undefined),
        E::Template { .. } | E::InstanceOf { .. } | E::Update { .. } => true,
        E::Unary { op, .. } => !matches!(op, U::Void),
        E::Binary { op, .. } => !matches!(op, B::And | B::Or | B::Nullish),
        _ => false,
    }
}
