//! Elements read by a literal index (`xs[0]`) that a test narrowed, where the program may put
//! another element there: a method that moves elements (`xs.shift()`), an assignment to an element
//! or to `length` (#6058). TypeScript goes on with what was tested; JavaScript reads the element
//! that is there now. So does Velt, and checks it only where the type the test left is needed:
//!
//! - After such a move of the array itself ([`FnCx::elements_moved`]) the element is read like a
//!   field that a cast was assigned to (`cast_narrowed`), until it is tested again.
//! - A move is not always seen there: it may come before the read in a loop, be made through
//!   another name of the array (`const row = m[0]; row.shift()`) or in a closure. In a function
//!   that moves any array's elements, `const v = xs[0]` holds the element as it is, a checked copy
//!   (`checked_copies`) that anything but a log or a template reads as what the test left.
//! - So does one where the array, or an object that holds it, is handed to code of the program
//!   (`drop(xs)`, `this.advance()`, #6099) between the test and the copy, which may move elements
//!   (`element_movers`).

use velt_common::Span;
use velt_syntax::{ast, visit};

use super::field_narrow::FieldToken;
use super::narrow::Fact;
use super::FnCx;
use crate::ctx::Item;
use crate::defs::FnSource;
use crate::hir::{LocalId, Nothing};

/// The methods of an array that put other elements at its indexes.
pub(super) const MOVES: &[&str] = &[
    "copyWithin",
    "fill",
    "pop",
    "reverse",
    "shift",
    "sort",
    "splice",
    "truncate",
    "unshift",
];

/// Finds code that may put another element at an index, of any array.
#[derive(Default)]
struct Moves(bool);

impl<'a> visit::Visit<'a> for Moves {
    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::ExprKind as E;
        self.0 |= match &e.kind {
            E::Call { callee, .. } => {
                matches!(&callee.kind, E::Member { prop, .. } if MOVES.contains(&prop.name.as_str()))
            }
            E::Assign { target, .. } | E::Update { target, .. } => writes_element(target),
            _ => false,
        };
    }
}

/// Does an assignment to `target` write an element or a `length`, also in a pattern (`[xs[0],
/// xs[1]] = [xs[1], xs[0]]`)?
pub(super) fn writes_element(target: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &target.kind {
        E::Index { .. } => true,
        E::Member { prop, .. } => prop.name == "length",
        E::Paren(x) | E::Spread(x) => writes_element(x),
        E::Assign { target, .. } => writes_element(target),
        E::Array(items) => items.iter().any(writes_element),
        E::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(_, x) | ast::ObjectProp::Spread(x) => writes_element(x),
            _ => false,
        }),
        _ => false,
    }
}

/// A variable or field path given to a call at offset `at`.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Given {
    path: Vec<String>,
    /// The call is a method of it, which reaches the arrays in it, not one that it is itself.
    inside: bool,
    at: u32,
}

/// What a function hands over.
#[derive(Default)]
pub(crate) struct Handed {
    given: Vec<Given>,
    /// The loops, whose calls run again before what is written above them.
    loops: Vec<Span>,
    /// The functions in it, whose calls run when they are called.
    fns: Vec<Span>,
}

/// Finds the variables and field paths given to calls: as an argument, in a literal there, or as
/// the object of a method.
struct HandedOver<'c, 'a> {
    /// Does this callee move no element: std's, but for a method in [`MOVES`], and the program's
    /// that `element_movers` knows?
    keeps: &'c dyn Fn(&'a ast::Expr) -> bool,
    found: Handed,
    /// Where the call being looked at is.
    at: u32,
}

impl<'a> visit::Visit<'a> for HandedOver<'_, 'a> {
    fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
        self.found.fns.push(body.span);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        use ast::StmtKind as S;
        if matches!(
            s.kind,
            S::While { .. } | S::DoWhile { .. } | S::For { .. } | S::ForOf { .. }
        ) {
            self.found.loops.push(s.span);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.at = e.span.lo;
        match &e.kind {
            ast::ExprKind::Call { callee, args, .. } if !(self.keeps)(callee) => {
                if let ast::ExprKind::Member { object, .. } = &callee.kind {
                    self.add(path_of(object), true);
                }
                args.iter().for_each(|a| self.given(a));
            }
            ast::ExprKind::New { args, .. } => args.iter().for_each(|a| self.given(a)),
            ast::ExprKind::Arrow { .. } => self.found.fns.push(e.span),
            _ => {}
        }
    }
}

impl HandedOver<'_, '_> {
    fn add(&mut self, path: Option<Vec<String>>, inside: bool) {
        let at = self.at;
        (self.found.given).extend(path.map(|path| Given { path, inside, at }));
    }

    /// Adds the paths a call gets with argument `e`.
    fn given(&mut self, e: &ast::Expr) {
        use ast::ExprKind as E;
        match &e.kind {
            E::Paren(x) => self.given(x),
            E::Cond { then, els, .. } => {
                self.given(then);
                self.given(els);
            }
            E::Binary {
                op: ast::BinaryOp::Nullish | ast::BinaryOp::Or,
                lhs,
                rhs,
            } => {
                self.given(lhs);
                self.given(rhs);
            }
            E::Array(xs) => xs.iter().for_each(|x| self.given(x)),
            E::Object(props) => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(_, v) => self.given(v),
                        ast::ObjectProp::Shorthand(k) => {
                            self.add(Some(vec![k.name.clone()]), false)
                        }
                        _ => {}
                    }
                }
            }
            _ => self.add(path_of(e), false),
        }
    }
}

/// The names of `x.a[0]`: the variable's, then each field's and literal index's. `None`: `e` is no
/// such path.
fn path_of(e: &ast::Expr) -> Option<Vec<String>> {
    use ast::ExprKind as E;
    match &e.kind {
        E::Ident(id) => Some(vec![id.name.clone()]),
        E::This | E::Super => Some(vec!["this".to_string()]),
        E::Paren(x) | E::NonNull(x) | E::Cast { expr: x, .. } => path_of(x),
        _ => {
            let (object, prop) = super::expr::member::member_view(e)?;
            let mut path = path_of(object)?;
            path.push(prop.name.clone());
            Some(path)
        }
    }
}

impl FnCx<'_, '_> {
    /// Is `l` the token of an element tested before its array put another one there
    /// ([`Self::elements_moved`])?
    pub(crate) fn element_moved(&self, l: LocalId) -> bool {
        self.f.moved_elements.contains(&l)
    }

    /// After a call of `callee`: a method that moves the elements of its array.
    pub(crate) fn note_moved_elements(&mut self, callee: &ast::Expr) {
        if self.f.field_tokens.is_empty() {
            return;
        }
        if let ast::ExprKind::Member { object, prop, .. } = &callee.kind {
            if MOVES.contains(&prop.name.as_str()) {
                self.elements_moved(object);
            }
        }
    }

    /// The elements of `array` read by literal indexes, and every path below them, may be others
    /// than those a test saw.
    pub(super) fn elements_moved(&mut self, array: &ast::Expr) {
        let at = match self.named_local(array) {
            Some(l) => Some((l, vec![])),
            None => match self.existing_global_token(array) {
                Some(t) => Some((t, vec![])),
                None => self.field_path(array, false),
            },
        };
        let Some((root, path)) = at else {
            return;
        };
        let element = |t: &&FieldToken| {
            t.root == root && t.path.starts_with(&path) && has_element(&t.path[path.len()..])
        };
        let tokens = self.f.field_tokens.iter();
        let moved: Vec<LocalId> = tokens.filter(element).map(|t| t.token).collect();
        self.f.moved_elements.extend(moved);
    }

    /// Is `l` the token of an element, or of a path below one, in a function that moves elements
    /// (module docs), read at `read`?
    pub(super) fn element_may_move(&self, l: LocalId, read: Span) -> bool {
        let Some((root, path)) = self.token_path(l).filter(|(_, p)| has_element(p)) else {
            return false;
        };
        self.moves_elements() || self.is_handed_over(root, path, (self.tested_at(l), read.lo))
    }

    /// Where the test was that narrowed element token `l` here (0: not known).
    fn tested_at(&self, l: LocalId) -> u32 {
        let mut scopes = self.f.scopes.iter().rev();
        let at = scopes.find_map(|s| s.tested_at.iter().rev().find(|(x, _)| *x == l));
        at.map_or(0, |(_, at)| *at)
    }

    /// Does the function being checked hand an array that `path` of variable `root` goes through to
    /// code of the program, by itself or in an object that holds it, between the test at offset
    /// `test` and the read at `read`? Also in a loop around the read that the test is not in, and in
    /// a function made there, which may be called between them.
    fn is_handed_over(&self, root: LocalId, path: &[String], (test, read): (u32, u32)) -> bool {
        let Some(root) = self.f.locals.get(root.0 as usize) else {
            // The token of a module variable, whose elements are read as they are already.
            return false;
        };
        let handed = self.handed_over.get_or_init(|| {
            let mut found = HandedOver {
                keeps: &|callee| {
                    self.is_std_callee(callee) || !self.cx.element_movers().may_move(callee)
                },
                found: Handed::default(),
                at: 0,
            };
            self.walk_body(&mut found);
            found.found
        });
        // The last index of an element: what is given at or above it reaches the element.
        let last = path.iter().rposition(|p| p.parse::<usize>().is_ok());
        let held = &path[..last.unwrap_or(0)];
        let has = |span: &Span, at: u32| (span.lo..span.hi).contains(&at);
        handed.given.iter().any(|g| {
            let Some((name, fields)) = g.path.split_first() else {
                return false;
            };
            *name == root.name
                && held.starts_with(fields)
                && !(g.inside && held.len() == fields.len())
                && (test < g.at && g.at < read
                    || (handed.loops.iter()).any(|s| has(s, g.at) && has(s, read) && !has(s, test))
                    || handed.fns.iter().any(|s| has(s, g.at) && !has(s, test)))
        })
    }

    /// Does nothing the function being checked runs replace what field path `l` of a variable holds
    /// (`element_movers`)? What a test of the path left is then still there. `members`: the test
    /// left some members of a union, one of which a number or a string may not be.
    pub(super) fn stays_as_tested(&mut self, l: LocalId, members: bool) -> bool {
        let Some((root, path)) = self.token_path(l) else {
            return false;
        };
        // A getter may answer anew though nothing was replaced.
        if path
            .iter()
            .any(|p| self.cx.element_movers().may_be_accessor(p))
        {
            return false;
        }
        let Some(root) = self.f.locals.get(root.0 as usize).map(|v| v.name.clone()) else {
            return false;
        };
        let source = (self.body_def).and_then(|d| self.cx.fn_info(d).source.get());
        let Some(FnSource::Decl(d)) = source else {
            return false;
        };
        !self
            .cx
            .element_movers()
            .may_replace(&d.sig.name.name, members)
            && !self.loses_facts(&root)
    }

    /// Is `callee` a function of std, or a method of one of its globals (`console.log`)?
    fn is_std_callee(&self, callee: &ast::Expr) -> bool {
        let id = match &callee.kind {
            ast::ExprKind::Ident(id) => id,
            ast::ExprKind::Member { object, .. } => match &object.kind {
                ast::ExprKind::Ident(id) => id,
                _ => return false,
            },
            _ => return false,
        };
        if self.is_local_name(&id.name) {
            return false;
        }
        // `import * as a`: a function of that module.
        if let Some(m) = self.cx.scopes[self.module].namespaces.get(&id.name) {
            return self.cx.scopes[*m].is_std;
        }
        match self.cx.lookup_item_at(self.module, &id.name, id.span) {
            Some(Item::Def(d)) => {
                let std = |m: usize| self.cx.scopes[m].is_std;
                matches!(self.cx.prelude.get(&id.name), Some(Item::Def(p)) if *p == d)
                    || self.cx.try_fn(d).is_some_and(|f| std(f.module))
            }
            Some(_) => false,
            None => true,
        }
    }

    /// Does the function being checked, with the closures in it, move elements of an array?
    fn moves_elements(&self) -> bool {
        *self.moves.get_or_init(|| {
            let mut moves = Moves::default();
            self.walk_body(&mut moves);
            moves.0
        })
    }

    /// Walks the function being checked, with the closures in it; false when it has no source.
    pub(super) fn walk_body<'v>(&self, v: &mut dyn visit::Visit<'v>) -> bool
    where
        Self: 'v,
    {
        let f = self.body_def.map(|d| self.cx.fn_info(d));
        let Some((f, source)) = f.and_then(|f| Some((f, f.source.get()?))) else {
            return false;
        };
        let body = match source {
            FnSource::Decl(d) => super::driver::decl_body(self.cx.modules[f.module], d),
            FnSource::Default(_, b) => b,
        };
        visit::walk_block(body, v);
        true
    }

    /// The facts `facts` of `a` in `a && b`, where `b` moves elements (`xs[0] !== null && xs.shift()
    /// !== undefined`): an element is not known to hold what `a` saw.
    pub(super) fn soften_moved(&self, facts: &mut [Fact], b: &ast::Expr) {
        let element = |l: LocalId| self.token_path(l).is_some_and(|(_, p)| has_element(p));
        if !(facts.iter()).any(|f| matches!(f, Fact::NonNull(l) if element(*l))) {
            return;
        }
        let mut moves = Moves::default();
        visit::walk_expr(b, &mut moves);
        if !moves.0 {
            return;
        }
        for f in facts {
            if let Fact::NonNull(l) = *f {
                if element(l) {
                    *f = Fact::Excludes(l, Nothing::Both);
                }
            }
        }
    }
}

/// Does path `path` go through an element read by a literal index?
fn has_element(path: &[String]) -> bool {
    path.iter().any(|p| p.parse::<usize>().is_ok())
}
