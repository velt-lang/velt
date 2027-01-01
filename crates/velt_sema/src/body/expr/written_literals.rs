//! Array literals whose elements the program may write through `any` (#4495): `const d: any =
//! [null, "s"]` beside `d[0] = 4`. Such an array holds any value, as an empty one does: with the
//! type of its elements a write of another type would stop the program where Node goes on.
//!
//! Only those, as an array with elements of one type is far cheaper to read once it is cast back
//! (`d as number[]`). They are told by name, module by module: the literal is what a variable or a
//! member is given (or pushed onto), a property of an object literal included (`{ list: [1] }` beside
//! `o.list.push("x")`, #6449), and an element of a variable, or of a member, of that name is
//! written, by an index or by a method that puts values in. Another variable of the same name only
//! makes a literal hold any value that needn't. A write through another name (a parameter given the
//! array, a variable the property was read into) isn't followed: it stops with a `TypeError` where
//! the value doesn't fit.
//!
//! The object of a property is one object with a type it is cast to that has an array there (`o as
//! { list: number[] }`), as a view, which can do less than an object of that type itself: no key
//! can be added to it, say. So a property's array holds any value only where a write may not fit
//! ([`Found::property_written`]): not where each value written is a literal of the type of its
//! elements, nor, where a value's type isn't known here, beside a type of the module that has an
//! array of one type under that name. There a value that doesn't fit stops with the `TypeError`.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use super::object_builtins::strip_parens;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, TyId, TyKind};

/// The array methods that put a value in.
const WRITERS: [&str; 5] = ["push", "unshift", "splice", "fill", "with"];

impl FnCx<'_, '_> {
    /// Is the array literal of `elems` at `span`, where a `t` is expected, one of these (module
    /// docs), or one with one in it?
    pub(super) fn written_literal(&mut self, t: TyId, elems: &[ast::Expr], span: Span) -> bool {
        let dynamic = self.is_any(t);
        dynamic && self.holds_written(elems, span)
            // (An `unknown` is written to through the types it is converted to.)
            || !dynamic && self.cx.dynamic(t).is_some() && elems.iter().any(|x| self.roomy(x))
    }

    fn holds_written(&mut self, elems: &[ast::Expr], span: Span) -> bool {
        self.written_span(span) || elems.iter().any(|x| self.holds_written_literal(x))
    }

    /// The array literal `e` of `elems` ([`Self::array_lit`]), noted where it is made as an `any`.
    pub(super) fn array_made(
        &mut self,
        (e, elems): (&ast::Expr, &[ast::Expr]),
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let made = self.array_lit(elems, exp, span);
        let dynamic = exp.is_some_and(|t| self.cx.dynamic(t).is_some());
        if dynamic && !self.cx.scopes[self.module].is_std {
            self.note_made(e, made.ty);
        }
        made
    }

    /// Notes the types of the object literals in `e`, of type `t`: a part of a literal made as an `any`,
    /// so its properties can be given room (`crate::deleted_props`).
    pub(super) fn note_made(&mut self, e: &ast::Expr, t: TyId) {
        let t = self.cx.present(t);
        match &strip_parens(e).kind {
            E::Array(xs) => {
                let elem = self.cx.ty.array_elem(t);
                (xs.iter().zip(elem.into_iter().cycle())).for_each(|(x, t)| self.note_made(x, t));
            }
            E::Object(props) => {
                for m in self.cx.union_members(t).unwrap_or_else(|| vec![t]) {
                    let TyKind::Adt(d, _) = *self.cx.ty.kind(m) else {
                        continue;
                    };
                    self.cx.object_impls.views.made.push(m);
                    self.cx.note_empty_held(m);
                    for p in props {
                        let field = |k: &ast::Ident| {
                            let fields = &self.cx.adt(d)?.fields;
                            fields.iter().find(|f| f.name == k.name).map(|f| f.ty)
                        };
                        if let ast::ObjectProp::KeyValue(k, v) = p {
                            field(k).into_iter().for_each(|t| self.note_made(v, t));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Is `e` an object literal with a property that holds anything (`crate::deleted_props`), or an array
    /// literal with one?
    fn roomy(&self, e: &ast::Expr) -> bool {
        match &strip_parens(e).kind {
            E::Array(xs) => xs.iter().any(|x| self.roomy(x)),
            E::Object(props) => props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(k, v) => self.widens_member(&k.name) || self.roomy(v),
                _ => false,
            }),
            _ => false,
        }
    }

    /// Is `e`, the value of a property of an object literal held as an `any`, one of these, or an
    /// object or array literal with one in it, or an object literal with a property that
    /// may be deleted (`crate::deleted_props`)? The property is an `any` then.
    pub(super) fn holds_written_literal(&mut self, e: &ast::Expr) -> bool {
        let e = strip_parens(e);
        match &e.kind {
            E::Array(xs) => self.holds_written(xs, e.span),
            E::NumArray(_) => self.written_span(e.span),
            E::Object(props) => props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(k, v) => {
                    self.deletes_member(&k.name)
                        || self.widens_member(&k.name)
                        || self.holds_written_literal(v)
                }
                _ => false,
            }),
            _ => false,
        }
    }

    /// Is the array literal at `span` of this module given to a name whose elements are written?
    fn written_span(&mut self, span: Span) -> bool {
        let m = self.module;
        if self.cx.scopes[m].is_std {
            return false;
        }
        self.written_in_module().literals.contains(&span)
    }

    fn written_in_module(&mut self) -> &Written {
        let m = self.module;
        if !self.cx.written_literals.contains_key(&m) {
            let written = Written::of(&self.cx.modules[m].ast);
            self.cx.written_literals.insert(m, written);
        }
        &self.cx.written_literals[&m]
    }

    /// Does the write at `index` (`o.list[i] = v`) name an element of an array: is a variable or a
    /// member of that name given an array literal in this module?
    pub(super) fn is_element_index(&mut self, index: Span) -> bool {
        self.written_in_module().indexes.contains(&index)
    }
}

/// What the names of a module say of its arrays (module docs).
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Written {
    /// The array literals whose elements are written.
    literals: FxHashSet<Span>,
    /// The indexes written of what is given an array literal ([`FnCx::is_element_index`]).
    indexes: FxHashSet<Span>,
}

impl Written {
    fn of(module: &ast::Module) -> Written {
        let mut found = Found::default();
        visit::walk_module(module, &mut found);
        Written {
            indexes: found.array_indexes(),
            literals: found.literals(),
        }
    }
}

/// Finds what the names of module `m` say again, where a reload put an edited module in its
/// place: bodies that were at `old` are at `new` now. False when that is another thing of a
/// literal or an index elsewhere: the body that has it, which the edit left alone, was checked as
/// before.
pub(crate) fn found_again(cx: &mut Ctx, m: usize, old: &[Span], new: &[Span]) -> bool {
    let Some(before) = cx.written_literals.remove(&m) else {
        return true;
    };
    let now = Written::of(&cx.modules[m].ast);
    let within = |s: &Span, bodies: &[Span]| bodies.iter().any(|b| b.lo <= s.lo && s.hi <= b.hi);
    let same = |before: &FxHashSet<Span>, now: &FxHashSet<Span>| {
        before.iter().all(|s| within(s, old) || now.contains(s))
            && now.iter().all(|s| within(s, new) || before.contains(s))
    };
    let same = same(&before.literals, &now.literals) && same(&before.indexes, &now.indexes);
    cx.written_literals.insert(m, now);
    same
}

/// What holds an array: the variable or the member of that name.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Holder<'a> {
    Variable(&'a str),
    Member(&'a str),
}

/// What a value written is, as far as it shows: a literal of one of these types, or anything.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Number,
    Text,
    Bool,
    Other,
}

/// What the walk of a module finds.
#[derive(Default)]
struct Found<'a> {
    /// What has its elements written, with the values.
    written: FxHashMap<Holder<'a>, FxHashSet<Kind>>,
    /// The array literals, by what they are given to.
    given: Vec<(Holder<'a>, &'a ast::Expr)>,
    /// Those that are properties of object literals, by their keys.
    properties: Vec<(&'a str, &'a ast::Expr)>,
    /// The indexes written, by what they are of.
    indexes: Vec<(Holder<'a>, Span)>,
    /// The names of the fields declared with an array of one type.
    typed: FxHashSet<&'a str>,
}

impl<'a> Found<'a> {
    fn array_indexes(&self) -> FxHashSet<Span> {
        let mut arrays: FxHashSet<Holder> = self.given.iter().map(|(n, _)| *n).collect();
        arrays.extend(self.properties.iter().map(|(n, _)| Holder::Member(n)));
        (self.indexes.iter())
            .filter(|(n, _)| arrays.contains(n))
            .map(|(_, at)| *at)
            .collect()
    }

    /// The literals of the names written, with the array literals in them.
    fn literals(self) -> FxHashSet<Span> {
        let mut out = FxHashSet::default();
        let mut work: Vec<&ast::Expr> = (self.given.iter())
            .filter(|(n, _)| self.written.contains_key(n))
            .map(|(_, e)| *e)
            .collect();
        work.extend(
            (self.properties.iter())
                .filter(|(n, e)| self.property_written(n, e))
                .map(|(_, e)| *e),
        );
        while let Some(e) = work.pop() {
            match &strip_parens(e).kind {
                E::Array(elems) => {
                    out.insert(strip_parens(e).span);
                    work.extend(elems);
                }
                E::NumArray(_) => {
                    out.insert(strip_parens(e).span);
                }
                _ => {}
            }
        }
        out
    }

    /// Does the array literal `e`, the property `name` of an object literal, have an element
    /// written that may not fit its elements (module docs)?
    fn property_written(&self, name: &'a str, e: &ast::Expr) -> bool {
        let Some(values) = self.written.get(&Holder::Member(name)) else {
            return false;
        };
        let of = match &strip_parens(e).kind {
            E::NumArray(_) => Kind::Number,
            E::Array(elems) => {
                let mut kinds = elems.iter().map(kind);
                match kinds.next() {
                    Some(first) if kinds.all(|k| k == first) => first,
                    _ => Kind::Other,
                }
            }
            _ => Kind::Other,
        };
        of == Kind::Other
            || values.iter().any(|&v| match v {
                Kind::Other => !self.typed.contains(name),
                v => v != of,
            })
    }

    fn give(&mut self, to: Option<Holder<'a>>, value: &'a ast::Expr) {
        if let (Some(to), true) = (to, is_array(value)) {
            self.given.push((to, value));
        }
    }

    /// `value` is put into the array `to` holds.
    fn put(&mut self, to: Option<Holder<'a>>, value: Kind) {
        if let Some(to) = to {
            self.written.entry(to).or_default().insert(value);
        }
    }

    /// `d[0] = …`: `d` is written.
    fn write(&mut self, target: &'a ast::Expr, value: Kind) {
        if let E::Index { object, index, .. } = &strip_parens(target).kind {
            let to = holder(object);
            self.put(to, value);
            self.indexes.extend(to.map(|n| (n, index.span)));
        }
    }

    /// The field `name` is declared with type `t`.
    fn declare(&mut self, name: &'a ast::Ident, t: &ast::TypeExpr) {
        if array_of_one(t) {
            self.typed.insert(&name.name);
        }
    }
}

/// Is `e` an array literal?
fn is_array(e: &ast::Expr) -> bool {
    matches!(strip_parens(e).kind, E::Array(_) | E::NumArray(_))
}

/// What `e` is, as far as it shows.
fn kind(e: &ast::Expr) -> Kind {
    match &strip_parens(e).kind {
        E::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. }) => Kind::Number,
        E::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } if kind(expr) == Kind::Number => Kind::Number,
        E::Lit(ast::Lit::Str(_)) | E::Template { .. } => Kind::Text,
        E::Lit(ast::Lit::Bool(_)) => Kind::Bool,
        _ => Kind::Other,
    }
}

/// Is `t` an array type (or a union with one) whose elements have one type: not `any`,
/// `unknown` or a union?
fn array_of_one(t: &ast::TypeExpr) -> bool {
    use ast::TypeExprKind as T;
    let named = |t: &ast::TypeExpr, names: [&str; 2]| match &t.kind {
        T::Named { path, .. } => matches!(&path[..], [n] if names.contains(&n.name.as_str())),
        _ => false,
    };
    let one = |e: &ast::TypeExpr| !named(e, ["any", "unknown"]) && !matches!(e.kind, T::Union(_));
    match &t.kind {
        T::Array(e) => one(e),
        T::Named { args, .. } => {
            named(t, ["Array", "ReadonlyArray"]) && args.first().is_some_and(one)
        }
        T::Union(ts) => ts.iter().any(array_of_one),
        _ => false,
    }
}

/// What holds the array `e`: a variable, or a member (`this.items`, `o["items"]`), also of an
/// element of it (`rows[0]`).
fn holder(e: &ast::Expr) -> Option<Holder<'_>> {
    match &strip_parens(e).kind {
        E::Ident(n) => Some(Holder::Variable(&n.name)),
        E::Member { prop, .. } => Some(Holder::Member(&prop.name)),
        E::Index { object, index, .. } => match &strip_parens(index).kind {
            E::Lit(ast::Lit::Str(key)) => Some(Holder::Member(key)),
            _ => holder(object),
        },
        // `o.items!.push(1)`.
        E::NonNull(expr) => holder(expr),
        _ => None,
    }
}

impl<'a> Visit<'a> for Found<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Interface(i) = &item.kind {
            i.fields.iter().for_each(|f| self.declare(&f.name, &f.ty));
        }
        if let ast::ItemKind::Class(c) = &item.kind {
            for f in &c.fields {
                self.declare(&f.name, &f.ty);
                if let Some(init) = &f.default {
                    self.give(Some(Holder::Member(&f.name.name)), init);
                }
            }
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        use ast::TypeExprKind as T;
        if let T::Object(fields) | T::IndexSig { fields, .. } = &t.kind {
            fields.iter().for_each(|f| self.declare(&f.name, &f.ty));
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(n), Some(init)) = (&v.pattern.kind, &v.init) {
            self.give(Some(Holder::Variable(&n.name)), init);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Assign { target, value, .. } => {
                self.write(target, kind(value));
                self.give(holder(target), value);
            }
            E::Update { target, .. } => self.write(target, Kind::Number),
            E::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::KeyValue(name, v) = p {
                        if is_array(v) {
                            self.properties.push((&name.name, v));
                        }
                    }
                }
            }
            E::Call { callee, args, .. } => {
                if let E::Member { object, prop, .. } = &strip_parens(callee).kind {
                    if WRITERS.contains(&prop.name.as_str()) {
                        let to = holder(object);
                        // What isn't a value put in: `splice(start, count, …)`, `with(i, v)`,
                        // `fill(v, start, end)`.
                        let values = match (prop.name.as_str(), args.len()) {
                            ("splice", n) => &args[n.min(2)..],
                            ("with", n) => &args[n.min(1)..],
                            ("fill", n) => &args[..n.min(1)],
                            _ => &args[..],
                        };
                        // A name without a value put in is one written as well.
                        if let Some(to) = to {
                            self.written.entry(to).or_default();
                        }
                        for a in values {
                            self.put(to, kind(a));
                            self.give(to, a);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
