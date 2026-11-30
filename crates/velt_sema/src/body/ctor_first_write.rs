//! A constructor's `this.f ??= v` / `this.f ||= v` that runs before anything could have assigned
//! own field `f` (#4082): JavaScript reads `undefined` there and assigns `v`, so the operator is
//! `this.f = v`, as tsc accepts it. The slot holds no value yet to test (a class field has no
//! object, a `number` field reads `0`, where `0 ?? v` would keep it), so such an operator is
//! checked as that plain assignment (`assign_as`).
//!
//! A source-order scan of the constructor's body, before it is checked. An operator counts when
//! it is not in a loop or a function, nothing before it in the body assigns `f`, and nothing
//! before it could run code that does: a call on `this` or `super`, `this` handed on (an
//! argument, a value, a closure), or a member of `this` that isn't a field (a setter, a getter,
//! a method). The scan is conservative: an operator it leaves out is checked as before.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, ExprKind as X, StmtKind as S};
use velt_syntax::visit::{walk_block, walk_expr, Visit};

/// The targets (spans) of the operators of the constructor body `body` that run first (module
/// docs). `own` are the class's own fields without a default, `fields` all its fields.
///
/// Also returns every `this.f ??= v` / `this.f ||= v` (not `&&=`, which never assigns an
/// unassigned field): its target, the field and whether it is `||=` (`ctor::logical_reads`).
pub(super) fn first_writes(
    body: &ast::Block,
    own: &[String],
    fields: &[String],
) -> (Vec<Span>, Vec<(Span, String, bool)>) {
    let mut scan = Scan {
        own,
        fields,
        set: FxHashSet::default(),
        tainted: false,
        nested: FxHashSet::default(),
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
    /// Code that could write a field may have run.
    tainted: bool,
    /// The spans of the expressions inside a loop or a function seen so far.
    nested: FxHashSet<Span>,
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

    /// Every expression of `f`'s body (a loop's, a closure's), seen as nested.
    fn nest(&mut self, walk: impl FnOnce(&mut Spans)) {
        let mut spans = Spans(vec![]);
        walk(&mut spans);
        self.nested.extend(spans.0);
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

/// The spans of every expression a walk visits.
struct Spans(Vec<Span>);

impl<'a> Visit<'a> for Spans {
    fn expr(&mut self, e: &'a ast::Expr) {
        self.0.push(e.span);
    }
}

impl<'a> Visit<'a> for Scan<'_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        if matches!(
            s.kind,
            S::While { .. } | S::DoWhile { .. } | S::For { .. } | S::ForOf { .. }
        ) {
            let one = ast::Block {
                stmts: vec![s.clone()],
                span: s.span,
            };
            self.nest(|v| walk_block(&one, v));
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            X::Arrow { .. } | X::Function(_) => {
                self.nest(|v| walk_expr(e, v));
                // A closure that mentions `this` may be called before the operator.
                struct HasThis(bool);
                impl<'a> Visit<'a> for HasThis {
                    fn expr(&mut self, e: &'a ast::Expr) {
                        self.0 |= matches!(e.kind, X::This);
                    }
                }
                let mut t = HasThis(false);
                walk_expr(e, &mut t);
                self.tainted |= t.0;
            }
            X::Assign { op, target, .. } => {
                if let (Some(BinaryOp::Nullish | BinaryOp::Or), Some(f)) =
                    (op, self.field_of(target))
                {
                    let or = matches!(op, Some(BinaryOp::Or));
                    self.logical.push((target.span, f.to_string(), or));
                    if !self.tainted
                        && !self.set.contains(f)
                        && self.own.iter().any(|x| x == f)
                        && !self.nested.contains(&e.span)
                    {
                        self.out.push(target.span);
                    }
                }
                self.writes(target);
            }
            X::Update { target, .. } => self.writes(target),
            X::Call { callee, .. } => {
                // A method of `this` or `super` may write a field.
                if let X::Member { object, .. } = &callee.kind {
                    if matches!(object.kind, X::This | X::Super) {
                        self.tainted = true;
                    }
                }
            }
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
