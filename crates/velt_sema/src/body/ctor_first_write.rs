//! A constructor's `this.f ??= v` / `this.f ||= v` that runs before anything could have assigned
//! own field `f` (#4082): JavaScript reads `undefined` there and assigns `v`, so the operator is
//! `this.f = v`, as tsc accepts it. The slot holds no value yet to test (a class field has no
//! object, a `number` field reads `0`, where `0 ?? v` would keep it), so such an operator is
//! checked as that plain assignment (`assign_as`).
//!
//! A source-order scan of the constructor's body, before it is checked. It decides only in
//! straight-line code: an operator counts when it comes before the first statement that isn't a
//! declaration or an expression (a branch, a loop, a `try`, a `return`), and before the first
//! expression that may run other code or skip some: a call (but `super(...)`, after which an own
//! field holds nothing yet, as in JavaScript), `this` handed on, a member of `this` that isn't a
//! field (a getter, a setter, a method), a computed member of `this`, `?:`, `&&`, `||`, `??`,
//! `await`, a closure, or a destructuring default. And nothing before it writes `f`.
//!
//! Every other `??=` / `||=` on a field reads it as it is (`ctor::logical_reads`): a class
//! instance, `Map` or function tests its slot (`FieldUnset`) and is assigned when it holds
//! nothing; any other type has a flag beside it that tells (`collect/set_flags.rs`).

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, ExprKind as X, PatternKind as P, StmtKind as S};
use velt_syntax::visit::{walk_block, walk_expr, Visit};

/// The targets (spans) of the operators of the constructor body `body` that run first (module
/// docs). `own` are the class's own fields without a default, `fields` all its fields.
///
/// Also returns every `this.f ??= v` / `this.f ||= v` (not `&&=`, which never assigns an
/// unassigned field): its target and the field (`ctor::logical_reads`); and every `&&=`, marked
/// `true`.
pub(crate) fn first_writes(
    body: &ast::Block,
    own: &[String],
    fields: &[String],
) -> (Vec<Span>, Vec<(Span, String, bool)>) {
    let mut scan = Scan {
        own,
        fields,
        set: FxHashSet::default(),
        tainted: false,
        member_this: FxHashSet::default(),
        out: vec![],
        logical: vec![],
    };
    walk_block(body, &mut scan);
    (scan.out, scan.logical)
}

struct Scan<'f> {
    own: &'f [String],
    fields: &'f [String],
    /// The fields written so far, in source order.
    set: FxHashSet<String>,
    /// Past the straight-line start: code that could write a field may have run, or some of the
    /// code before may not have.
    tainted: bool,
    /// The `this` of each `this.x` seen (by span), which is no escape.
    member_this: FxHashSet<Span>,
    out: Vec<Span>,
    logical: Vec<(Span, String, bool)>,
}

impl Scan<'_> {
    fn field_of<'e>(&self, e: &'e ast::Expr) -> Option<&'e str> {
        match &e.kind {
            X::Paren(x) => self.field_of(x),
            X::Member { object, prop, .. } if matches!(object.kind, X::This) => {
                Some(prop.name.as_str())
            }
            _ => None,
        }
    }

    /// Each field written in assignment target `t` (`this.a`, `[this.a, this.b]`, …).
    fn writes(&mut self, t: &ast::Expr) {
        struct Targets<'s>(&'s mut Vec<String>);
        impl<'a> Visit<'a> for Targets<'_> {
            fn expr(&mut self, e: &'a ast::Expr) {
                if let X::Member { object, prop, .. } = &e.kind {
                    if matches!(object.kind, X::This) {
                        self.0.push(prop.name.clone());
                    }
                }
            }
        }
        let mut names = vec![];
        walk_expr(t, &mut Targets(&mut names));
        self.set.extend(names);
    }
}

/// Does pattern `p` have a default value anywhere (`{ a = f() }`, `[x = 1]`)?
fn has_default(p: &ast::Pattern) -> bool {
    match &p.kind {
        P::Default { .. } => true,
        P::Object { fields, .. } => fields.iter().any(|(_, q)| has_default(q)),
        P::Array { elems, .. } => elems.iter().any(has_default),
        P::Ident(_) | P::Wildcard => false,
    }
}

impl<'a> Visit<'a> for Scan<'_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        if !matches!(s.kind, S::Var(_) | S::Expr(_)) {
            self.tainted = true;
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if has_default(&v.pattern) {
            self.tainted = true;
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            X::Arrow { .. }
            | X::Function(_)
            | X::Await(_)
            | X::Cond { .. }
            | X::Binary {
                op: BinaryOp::And | BinaryOp::Or | BinaryOp::Nullish,
                ..
            } => self.tainted = true,
            X::Index { object, .. } if matches!(object.kind, X::This) => self.tainted = true,
            // Any call may write a field (through `this`, or what holds it), but `super(...)`.
            X::Call { callee, .. } if !matches!(callee.kind, X::Super) => self.tainted = true,
            X::Assign { op, target, .. } => {
                if let (Some(BinaryOp::Nullish | BinaryOp::Or), Some(f)) =
                    (op, self.field_of(target))
                {
                    self.logical.push((target.span, f.to_string(), false));
                    if !self.tainted && !self.set.contains(f) && self.own.iter().any(|x| x == f) {
                        self.out.push(target.span);
                    }
                }
                // `&&=`: tested for a slot that holds nothing (`ctor_logical`), never a first write.
                if let (Some(BinaryOp::And), Some(f)) = (op, self.field_of(target)) {
                    self.logical.push((target.span, f.to_string(), true));
                }
                // A destructuring assignment, which may hold defaults (`({ a = f() } = o)`).
                if self.field_of(target).is_none() && !matches!(target.kind, X::Ident(_)) {
                    self.tainted = true;
                }
                self.writes(target);
            }
            X::Update { target, .. } => self.writes(target),
            X::Member { object, prop, .. } if matches!(object.kind, X::This) => {
                self.member_this.insert(object.span);
                // A getter, setter or method: its code may write a field.
                if !self.fields.contains(&prop.name) {
                    self.tainted = true;
                }
            }
            // `this` handed on.
            X::This if !self.member_this.contains(&e.span) => self.tainted = true,
            _ => {}
        }
    }
}
