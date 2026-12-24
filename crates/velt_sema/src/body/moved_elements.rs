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

use velt_syntax::{ast, visit};

use super::field_narrow::FieldToken;
use super::narrow::Fact;
use super::FnCx;
use crate::defs::FnSource;
use crate::hir::{LocalId, Nothing};

/// The methods of an array that put other elements at its indexes.
const MOVES: &[&str] = &[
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
fn writes_element(target: &ast::Expr) -> bool {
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
    /// (module docs)?
    pub(super) fn element_may_move(&self, l: LocalId) -> bool {
        self.token_path(l).is_some_and(|(_, p)| has_element(p)) && self.moves_elements()
    }

    /// Does the function being checked, with the closures in it, move elements of an array?
    fn moves_elements(&self) -> bool {
        *self.moves.get_or_init(|| {
            let f = self.body_def.map(|d| self.cx.fn_info(d));
            let Some((f, source)) = f.and_then(|f| Some((f, f.source.get()?))) else {
                return false;
            };
            let mut moves = Moves::default();
            let body = match source {
                FnSource::Decl(d) => super::driver::decl_body(self.cx.modules[f.module], d),
                FnSource::Default(_, b) => b,
            };
            visit::walk_block(body, &mut moves);
            moves.0
        })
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
