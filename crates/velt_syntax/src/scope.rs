//! Free value references: the identifiers of a module that name a value nothing in their scope
//! declares, as JavaScript scopes them. Bindings are imports (not `import type`), top-level and
//! block-level declarations (functions, classes, structs, enums, `const`/`let`, the whole block
//! being their scope), parameters, the name of a function expression, `for` and `for … of`
//! variables and `catch` parameters. Types are not values: interfaces and type aliases neither
//! bind nor refer, but a type query of one name (`typeof x` in a type) refers to the value `x`
//! as an expression there would (a query of a defined name is the type of its literal).
//!
//! The build-time constants of `define` replace exactly these references ([`crate::parse_with`]),
//! as esbuild's `define` does, and the loader reports an ambient constant without a value only
//! when a module refers to it so.

use crate::ast::*;

/// The identifier expressions (and shorthand properties, `{ x }`, and one-name type queries,
/// `typeof x`) of `module` that refer to a name for which `wanted` holds and that nothing in
/// scope declares, in source order.
pub fn free_values<'a>(
    module: &'a Module,
    wanted: &(dyn Fn(&str) -> bool + Sync),
) -> Vec<&'a Ident> {
    crate::on_parser_thread(|| {
        let mut out = walk_module(module, wanted).out;
        out.sort_by_key(|id| id.span.lo);
        out
    })
}

/// Does anything in `module` declare a value named `name`, in any scope (a parameter, a local,
/// a function, a class, an import)?
pub fn declares(module: &Module, name: &str) -> bool {
    crate::on_parser_thread(|| walk_module(module, &|n| n == name).declared.get())
}

/// A use of a value, and the name in scope that declares it: an import's, a top-level declaration's or an
/// inner one's (`None`: nothing in the module).
pub type Use<'a> = (&'a Ident, Option<&'a Ident>);

/// Every use of a value by its name in `module`, in source order, and the names a scope declares again.
/// More counts than for [`free_values`]: the class of `new`, `instanceof`, `extends` and a struct's
/// literal, which is looked up as a value as well as a type, the names in decorators, the first name of
/// `typeof a.b` in a type, and the parameter a type predicate tells of.
pub fn uses(module: &Module) -> (Vec<Use<'_>>, Vec<&Ident>) {
    crate::on_parser_thread(|| {
        let mut w = Walker::new(&|_| true);
        w.uses = Some(vec![]);
        w.module(module);
        let mut uses = w.uses.unwrap_or_default();
        uses.sort_by_key(|(id, _)| id.span.lo);
        (uses, w.twice)
    })
}

/// The walk of `module` for the names `wanted` holds for.
fn walk_module<'a, 'w>(
    module: &'a Module,
    wanted: &'w (dyn Fn(&str) -> bool + Sync),
) -> Walker<'a, 'w> {
    let mut w = Walker::new(wanted);
    w.module(module);
    w
}

/// The identifiers of expression `e` (an arrow function, say) that name a value nothing inside
/// `e` declares, as [`free_values`] finds them: the names `e` takes from its surroundings.
pub fn free_in_expr(e: &Expr) -> Vec<&Ident> {
    let mut w = Walker::new(&|_| true);
    w.expr(e);
    w.out
}

/// A variable of a function that a declaration nested in it (a function, a class) uses.
pub struct Taken<'a> {
    pub used: &'a Ident,
    /// The names of the nested declarations between the variable and its use, outermost first.
    pub by: Vec<&'a Ident>,
}

/// The variables (parameters, `const`s, loops' and `catch`es') that declarations nested in a function
/// use from around them, in source order. A nearer declaration of the name is what is used.
pub fn taken_from_around(module: &Module) -> Vec<Taken<'_>> {
    crate::on_parser_thread(|| {
        let mut w = Walker::new(&|_| true);
        w.around = Some(Around::default());
        w.module(module);
        let mut taken = w.around.map(|a| a.taken).unwrap_or_default();
        taken.sort_by_key(|t| t.used.span.lo);
        taken
    })
}

/// What [`taken_from_around`] keeps of where the walk is.
#[derive(Default)]
struct Around<'a> {
    /// The nested declarations the walk is in, each with how many scopes are around it.
    nested: Vec<(usize, &'a Ident)>,
    /// The names nested declarations have given, which are no variables.
    declared: std::cell::RefCell<std::collections::HashSet<*const Ident>>,
    taken: Vec<Taken<'a>>,
}

struct Walker<'a, 'w> {
    wanted: &'w (dyn Fn(&str) -> bool + Sync),
    /// The wanted names each enclosing scope declares, innermost last.
    scopes: Vec<Vec<&'a Ident>>,
    out: Vec<&'a Ident>,
    /// A wanted name is declared somewhere.
    declared: std::cell::Cell<bool>,
    /// Every use with its declaration, for [`uses`].
    uses: Option<Vec<Use<'a>>>,
    /// The names declared again in one scope, for [`uses`].
    twice: Vec<&'a Ident>,
    /// For [`taken_from_around`].
    around: Option<Around<'a>>,
}

impl<'a, 'w> Walker<'a, 'w> {
    fn new(wanted: &'w (dyn Fn(&str) -> bool + Sync)) -> Self {
        Walker {
            wanted,
            scopes: vec![],
            out: vec![],
            declared: std::cell::Cell::new(false),
            uses: None,
            twice: vec![],
            around: None,
        }
    }

    fn module(&mut self, module: &'a Module) {
        let mut top = vec![];
        for item in &module.items {
            self.item_names(item, &mut top);
        }
        self.enter(top);
        module.items.iter().for_each(|item| self.item(item));
    }

    fn enter(&mut self, names: Vec<&'a Ident>) {
        if self.uses.is_some() {
            let again = |(i, id): (usize, &&'a Ident)| {
                names[..i].iter().any(|n| n.name == id.name).then_some(*id)
            };
            self.twice
                .extend(names.iter().enumerate().filter_map(again));
        }
        self.scopes.push(names);
    }

    fn bind(&self, id: &'a Ident, names: &mut Vec<&'a Ident>) {
        if (self.wanted)(&id.name) {
            names.push(id);
            self.declared.set(true);
        }
    }

    /// What declares `name` where the walk is.
    fn bound(&self, name: &str) -> Option<&'a Ident> {
        let scopes = self.scopes.iter().rev();
        let mut here = scopes.filter_map(|s| s.iter().rev().find(|id| id.name == name));
        here.next().copied()
    }

    /// The class at the head of type `t`, a value too.
    fn class(&mut self, t: &'a TypeExpr) {
        if self.uses.is_some() || self.around.is_some() {
            if let TypeExprKind::Named { path, .. } = &t.kind {
                path.first().into_iter().for_each(|id| self.reference(id));
            }
        }
    }

    fn decorators(&mut self, ds: &'a [Decorator]) {
        if self.uses.is_some() {
            ds.iter().for_each(|d| self.expr(&d.expr));
        }
    }

    fn reference(&mut self, id: &'a Ident) {
        if !(self.wanted)(&id.name) {
            return;
        }
        let bound = self.bound(&id.name);
        if self.around.as_ref().is_some_and(|a| !a.nested.is_empty()) {
            self.note_taken(id);
        }
        if let Some(uses) = &mut self.uses {
            uses.push((id, bound));
        }
        if bound.is_none() {
            self.out.push(id);
        }
    }

    /// Notes a use of `id` in a nested declaration, if it is of a variable around that.
    fn note_taken(&mut self, id: &'a Ident) {
        let has = |s: &Vec<&'a Ident>| s.iter().any(|b| b.name == id.name);
        // (The first scope is the module's.)
        let Some(depth) = self.scopes.iter().rposition(has).filter(|d| *d > 0) else {
            return;
        };
        let bound = self.bound(&id.name).map(std::ptr::from_ref);
        let Some(around) = &mut self.around else {
            return;
        };
        if bound.is_some_and(|b| around.declared.get_mut().contains(&b)) {
            return;
        }
        let inside = around.nested.iter().filter(|(outside, _)| depth < *outside);
        let by: Vec<_> = inside.map(|(_, name)| *name).collect();
        if !by.is_empty() {
            around.taken.push(Taken { used: id, by });
        }
    }

    /// The values `item` declares in its scope.
    fn item_names(&self, item: &'a Item, names: &mut Vec<&'a Ident>) {
        match &item.kind {
            ItemKind::Import(imp) => {
                if item.exported {
                    return; // A re-export or `export { a }` binds nothing.
                }
                for n in imp.names.iter().filter(|n| !n.type_only) {
                    self.bind(n.alias.as_ref().unwrap_or(&n.name), names);
                }
                if let Some(ns) = &imp.namespace {
                    self.bind(ns, names);
                }
            }
            ItemKind::Function(f) => self.bind(&f.sig.name, names),
            ItemKind::ExternFn(sig) => self.bind(&sig.name, names),
            ItemKind::Struct(t) | ItemKind::Class(t) => self.bind(&t.name, names),
            ItemKind::Enum(e) => self.bind(&e.name, names),
            ItemKind::Var(v) => self.pattern_names(&v.pattern, names),
            ItemKind::Interface(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Extend(_)
            | ItemKind::Augment(_)
            | ItemKind::Namespace(_) => {}
        }
    }

    fn pattern_names(&self, p: &'a Pattern, names: &mut Vec<&'a Ident>) {
        match &p.kind {
            PatternKind::Ident(id) => self.bind(id, names),
            PatternKind::Wildcard => {}
            PatternKind::Object { fields, rest } => {
                fields
                    .iter()
                    .for_each(|(_, p)| self.pattern_names(p, names));
                rest.iter().for_each(|r| self.bind(r, names));
            }
            PatternKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.pattern_names(p, names));
                rest.iter().for_each(|r| self.bind(r, names));
            }
            PatternKind::Default { pattern, .. } => self.pattern_names(pattern, names),
        }
    }

    /// The default values inside pattern `p`.
    fn pattern_defaults(&mut self, p: &'a Pattern) {
        match &p.kind {
            PatternKind::Ident(_) | PatternKind::Wildcard => {}
            PatternKind::Object { fields, .. } => {
                fields.iter().for_each(|(_, p)| self.pattern_defaults(p));
            }
            PatternKind::Array { elems, .. } => elems.iter().for_each(|p| self.pattern_defaults(p)),
            PatternKind::Default { pattern, value } => {
                self.pattern_defaults(pattern);
                self.expr(value);
            }
        }
    }

    fn item(&mut self, item: &'a Item) {
        match &item.kind {
            ItemKind::Function(f) => self.function(f, None),
            ItemKind::Struct(t) | ItemKind::Class(t) => {
                self.decorators(&t.decorators);
                t.extends.iter().for_each(|t| self.class(t));
                for field in &t.fields {
                    self.decorators(&field.decorators);
                    self.ty(&field.ty);
                    if let Some(e) = &field.default {
                        self.expr(e);
                    }
                }
                if let Some(ctor) = &t.constructor {
                    self.function(ctor, None);
                }
                t.methods.iter().for_each(|m| self.function(&m.decl, None));
            }
            ItemKind::Interface(i) => {
                i.fields.iter().for_each(|f| self.ty(&f.ty));
                i.call_sigs.iter().for_each(|s| self.signature(&s.sig));
                for m in &i.methods {
                    match &m.body {
                        Some(body) => self.body(&m.sig, body, None),
                        None => self.signature(&m.sig),
                    }
                }
            }
            ItemKind::Extend(ext) => ext
                .methods
                .iter()
                .for_each(|m| self.function(&m.decl, None)),
            ItemKind::Enum(e) => {
                self.decorators(&e.decorators);
                // A member's value names the enum's members (`B = A + 1`). [`uses`] knows of no
                // declaration of theirs.
                let mut names = vec![];
                if self.uses.is_none() {
                    e.variants
                        .iter()
                        .for_each(|v| self.bind(&v.name, &mut names));
                }
                self.enter(names);
                e.variants
                    .iter()
                    .filter_map(|v| v.discriminant.as_ref())
                    .for_each(|d| self.expr(d));
                self.scopes.pop();
            }
            ItemKind::Var(v) => self.var(v),
            ItemKind::TypeAlias(a) => self.ty(&a.ty),
            ItemKind::Augment(a) => a.items.iter().for_each(|i| self.item(i)),
            ItemKind::Namespace(n) => n.items.iter().for_each(|i| self.item(i)),
            ItemKind::ExternFn(sig) => self.signature(sig),
            ItemKind::Import(_) => {}
        }
    }

    /// A signature without a body: its types, with its parameters in scope.
    fn signature(&mut self, sig: &'a FnSig) {
        let mut names = vec![];
        for p in &sig.params {
            match &p.pattern {
                Some(pat) => self.pattern_names(pat, &mut names),
                None => self.bind(&p.name, &mut names),
            }
        }
        self.enter(names);
        self.sig_types(sig);
        self.scopes.pop();
    }

    /// The parameter, return and `throws` types of `sig`.
    fn sig_types(&mut self, sig: &'a FnSig) {
        self.decorators(&sig.decorators);
        sig.params
            .iter()
            .for_each(|p| self.decorators(&p.decorators));
        sig.params.iter().for_each(|p| self.ty(&p.ty));
        sig.ret
            .iter()
            .chain(sig.throws.as_deref())
            .for_each(|t| self.ty(t));
    }

    /// The type queries in type `t`.
    fn ty(&mut self, t: &'a TypeExpr) {
        use TypeExprKind as T;
        match &t.kind {
            T::Query(path) => match path.as_slice() {
                // (A type is no use of the variable.)
                [_] if self.around.is_some() => {}
                [id] => self.reference(id),
                [id, ..] if self.uses.is_some() => self.reference(id),
                _ => {}
            },
            T::Named { args, .. } => args.iter().for_each(|a| self.ty(a)),
            T::Array(x)
            | T::Construct { ty: x, .. }
            | T::KeyOf(x)
            | T::Weak(x)
            | T::TupleRest(x)
            | T::TupleOptional(x) => self.ty(x),
            T::GenericFunction { ty, .. } => self.ty(ty),
            T::Tuple { elems: xs, .. } | T::Union(xs) | T::Intersection(xs) => {
                xs.iter().for_each(|x| self.ty(x));
            }
            T::Function {
                params,
                ret,
                throws,
                ..
            } => {
                params.iter().for_each(|p| self.ty(p));
                self.ty(ret);
                throws.iter().for_each(|x| self.ty(x));
            }
            T::Indexed { object, key } => {
                self.ty(object);
                self.ty(key);
            }
            T::Object(fields) => fields.iter().for_each(|f| self.ty(&f.ty)),
            T::IndexSig {
                fields, key, value, ..
            } => {
                fields.iter().for_each(|f| self.ty(&f.ty));
                self.ty(&key.ty);
                self.ty(value);
            }
            T::Predicate { param, ty, .. } => {
                if self.uses.is_some() {
                    self.reference(param);
                }
                ty.iter().for_each(|x| self.ty(x));
            }
            T::Callable { sigs, members } => {
                sigs.iter().for_each(|s| self.signature(&s.sig));
                self.ty(members);
            }
            // `infer X` and a mapped type's key bind type names, not values: the sub-types are
            // walked for type queries as everywhere else.
            T::Conditional(c) => {
                for x in [&c.check, &c.extends, &c.then, &c.else_] {
                    self.ty(x);
                }
            }
            T::Mapped(m) => {
                self.ty(&m.source);
                m.name.iter().for_each(|x| self.ty(x));
                self.ty(&m.value);
            }
            T::TemplateLiteral { types, .. } => types.iter().for_each(|x| self.ty(x)),
            T::Infer(_) | T::Literal(_) | T::Null | T::Undefined | T::Void => {}
        }
    }

    /// A function, method or constructor; `own` is a function expression's name, which its
    /// body sees.
    fn function(&mut self, f: &'a FnDecl, own: Option<&'a Ident>) {
        self.body(&f.sig, &f.body, own);
    }

    fn body(&mut self, sig: &'a FnSig, body: &'a Block, own: Option<&'a Ident>) {
        let mut names = vec![];
        if let Some(own) = own.filter(|o| !o.name.is_empty()) {
            self.bind(own, &mut names);
        }
        for p in &sig.params {
            match &p.pattern {
                Some(pat) => self.pattern_names(pat, &mut names),
                None => self.bind(&p.name, &mut names),
            }
        }
        self.enter(names);
        self.sig_types(sig);
        for p in &sig.params {
            if let Some(d) = &p.default {
                self.expr(d);
            }
            if let Some(pat) = &p.pattern {
                self.pattern_defaults(pat);
            }
        }
        self.body_block(&body.stmts, own.filter(|o| !o.name.is_empty()).is_some());
        self.scopes.pop();
    }

    /// The block of a function whose parameters are the innermost scope, after its own name if it is
    /// `named`: a name declared in it is none of theirs.
    fn body_block(&mut self, stmts: &'a [Stmt], named: bool) {
        if self.uses.is_some() {
            let mut names = vec![];
            self.block_names(stmts, &mut names);
            let params = self.scopes.last().map_or(&[][..], |s| s.as_slice());
            let params = &params[usize::from(named).min(params.len())..];
            names.retain(|id| params.iter().any(|p| p.name == id.name));
            self.twice.extend(names);
        }
        self.block(stmts);
    }

    fn var(&mut self, v: &'a VarDecl) {
        if let Some(t) = &v.ty {
            self.ty(t);
        }
        self.pattern_defaults(&v.pattern);
        if let Some(init) = &v.init {
            self.expr(init);
        }
    }

    /// The names statements `stmts` declare in their block.
    fn block_names(&self, stmts: &'a [Stmt], names: &mut Vec<&'a Ident>) {
        for s in stmts {
            match &s.kind {
                StmtKind::Var(v) => self.pattern_names(&v.pattern, names),
                StmtKind::Item(item) => {
                    let from = names.len();
                    self.item_names(item, names);
                    if let Some(around) = &self.around {
                        let new = names[from..].iter().map(|id| std::ptr::from_ref(*id));
                        around.declared.borrow_mut().extend(new);
                    }
                }
                _ => {}
            }
        }
    }

    fn block(&mut self, stmts: &'a [Stmt]) {
        let mut names = vec![];
        self.block_names(stmts, &mut names);
        self.enter(names);
        stmts.iter().for_each(|s| self.stmt(s));
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::Var(v) => self.var(v),
            StmtKind::Expr(e) | StmtKind::Throw(e) | StmtKind::Return(Some(e)) => self.expr(e),
            StmtKind::Return(None)
            | StmtKind::Break(_)
            | StmtKind::Continue(_)
            | StmtKind::Empty => {}
            StmtKind::If { cond, then, els } => {
                self.expr(cond);
                self.block(&then.stmts);
                if let Some(els) = els {
                    self.stmt(els);
                }
            }
            StmtKind::While { cond, body } | StmtKind::DoWhile { body, cond } => {
                self.expr(cond);
                self.block(&body.stmts);
            }
            StmtKind::For {
                init,
                cond,
                update,
                body,
            } => {
                let mut names = vec![];
                if let Some(init) = init {
                    self.block_names(std::slice::from_ref(init), &mut names);
                }
                self.enter(names);
                if let Some(init) = init {
                    self.stmt(init);
                }
                cond.iter().for_each(|c| self.expr(c));
                update.iter().for_each(|u| self.expr(u));
                self.block(&body.stmts);
                self.scopes.pop();
            }
            StmtKind::ForOf {
                pattern,
                iter,
                body,
                ..
            } => {
                // The loop variables are in scope (uninitialized) in the iterated expression too.
                let mut names = vec![];
                self.pattern_names(pattern, &mut names);
                self.enter(names);
                self.expr(iter);
                self.pattern_defaults(pattern);
                self.block(&body.stmts);
                self.scopes.pop();
            }
            StmtKind::Block(b) | StmtKind::Unsafe(b) => self.block(&b.stmts),
            StmtKind::Labeled { body, .. } => self.stmt(body),
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                self.expr(discriminant);
                let mut names = vec![];
                for case in cases {
                    self.block_names(&case.body, &mut names);
                }
                self.enter(names);
                for case in cases {
                    case.test.iter().for_each(|t| self.expr(t));
                    case.body.iter().for_each(|s| self.stmt(s));
                }
                self.scopes.pop();
            }
            StmtKind::Try {
                body,
                catch,
                finally,
            } => {
                self.block(&body.stmts);
                if let Some((param, b)) = catch {
                    let mut names = vec![];
                    if let Some(p) = param {
                        self.pattern_names(p, &mut names);
                    }
                    self.enter(names);
                    if let Some(p) = param {
                        self.pattern_defaults(p);
                    }
                    self.body_block(&b.stmts, false);
                    self.scopes.pop();
                }
                if let Some(b) = finally {
                    self.block(&b.stmts);
                }
            }
            StmtKind::Item(item) => self.nested_item(item),
        }
    }

    /// A declaration in a block.
    fn nested_item(&mut self, item: &'a Item) {
        let name = match &item.kind {
            ItemKind::Function(f) => Some(&f.sig.name),
            ItemKind::Struct(t) | ItemKind::Class(t) => Some(&t.name),
            ItemKind::Enum(e) => Some(&e.name),
            ItemKind::Interface(i) => Some(&i.name),
            _ => None,
        };
        let outside = self.scopes.len();
        if let (Some(around), Some(name)) = (&mut self.around, name) {
            around.nested.push((outside, name));
            self.item(item);
            self.around.as_mut().and_then(|a| a.nested.pop());
        } else {
            self.item(item);
        }
    }

    fn exprs(&mut self, es: &'a [Expr]) {
        es.iter().for_each(|e| self.expr(e));
    }

    fn expr(&mut self, e: &'a Expr) {
        use ExprKind as E;
        match &e.kind {
            E::Ident(id) => self.reference(id),
            E::Lit(_) | E::NumArray(_) | E::This | E::Super => {}
            E::Template { exprs, .. } | E::Array(exprs) | E::Comma(exprs) => self.exprs(exprs),
            E::Unary { expr, .. }
            | E::Update { target: expr, .. }
            | E::Spread(expr)
            | E::Await(expr)
            | E::Paren(expr)
            | E::NonNull(expr)
            | E::Unsafe(expr)
            | E::Member { object: expr, .. } => self.expr(expr),
            E::Cast { expr, ty } => {
                self.expr(expr);
                self.ty(ty);
            }
            E::InstanceOf { expr, ty } => {
                self.expr(expr);
                self.class(ty);
                self.ty(ty);
            }
            E::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            E::Assign { target, value, .. } => {
                self.expr(target);
                self.expr(value);
            }
            E::Cond { cond, then, els } => {
                self.expr(cond);
                self.expr(then);
                self.expr(els);
            }
            E::Call {
                callee,
                type_args,
                args,
                ..
            } => {
                self.expr(callee);
                type_args.iter().for_each(|t| self.ty(t));
                self.exprs(args);
            }
            E::New { class, args } => {
                self.class(class);
                self.exprs(args);
            }
            E::Yield { arg, .. } => {
                if let Some(a) = arg {
                    self.expr(a);
                }
            }
            E::Index {
                object,
                index,
                more,
                ..
            } => {
                self.expr(object);
                self.expr(index);
                for k in more {
                    self.expr(k);
                }
            }
            E::Object(props) | E::StructLit { props, .. } => {
                if let E::StructLit { name, .. } = &e.kind {
                    self.class(name);
                }
                for p in props {
                    match p {
                        ObjectProp::KeyValue(_, x) | ObjectProp::Spread(x) => self.expr(x),
                        ObjectProp::Shorthand(id) => self.reference(id),
                        ObjectProp::Method(f) => self.function(f, None),
                    }
                }
            }
            E::Function(f) => self.function(f, Some(&f.sig.name)),
            E::Arrow {
                params, ret, body, ..
            } => {
                let mut names = vec![];
                for p in params {
                    match &p.pattern {
                        Some(pat) => self.pattern_names(pat, &mut names),
                        None => self.bind(&p.name, &mut names),
                    }
                }
                self.enter(names);
                params
                    .iter()
                    .filter_map(|p| p.ty.as_ref())
                    .chain(ret)
                    .for_each(|t| self.ty(t));
                for p in params {
                    if let Some(d) = &p.default {
                        self.expr(d);
                    }
                    if let Some(pat) = &p.pattern {
                        self.pattern_defaults(pat);
                    }
                }
                match body {
                    ArrowBody::Expr(x) => self.expr(x),
                    ArrowBody::Block(b) => self.body_block(&b.stmts, false),
                }
                self.scopes.pop();
            }
            E::Jsx(el) => self.jsx(el),
        }
    }

    fn jsx(&mut self, el: &'a JsxElement) {
        if let Some(id) = el.tag_root() {
            self.reference(id);
        }
        for attr in &el.attrs {
            match attr {
                JsxAttr::Spread { expr, .. }
                | JsxAttr::Named {
                    value: Some(JsxAttrValue::Expr { expr, .. }),
                    ..
                } => self.expr(expr),
                JsxAttr::Named {
                    value: Some(JsxAttrValue::Element(inner)),
                    ..
                } => self.jsx(inner),
                JsxAttr::Named { .. } => {}
            }
        }
        for child in &el.children {
            match child {
                JsxChild::Expr {
                    expr: Some(expr), ..
                }
                | JsxChild::Spread { expr, .. } => self.expr(expr),
                JsxChild::Element(inner) => self.jsx(inner),
                JsxChild::Text { .. } | JsxChild::Expr { expr: None, .. } => {}
            }
        }
    }
}

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;
