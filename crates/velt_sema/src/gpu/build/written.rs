//! What stands in the program where a value is that no graphics card can make: an error names it
//! as it is written (`performance.now`), whatever std or the check of types made of it.

use velt_common::{Diagnostic, Span};
use velt_syntax::{ast, visit};

use super::{Builder, Reported};
use crate::body::switch::cases::source_text;
use crate::defs::DefInfo;
use crate::hir::{self, Callee, DefId, ExprKind as H, FloatTy, TyKind};
use crate::type_level::inline::type_text;

/// An expression of the program.
enum Written {
    /// `f(…)`, `xs.map(…)`: what is called.
    Call(String),
    /// `new C(…)`.
    New(String),
    /// `a == b` and the like.
    Compared,
}

struct Find {
    at: Span,
    found: Option<Written>,
}

impl<'a> visit::Visit<'a> for Find {
    fn expr(&mut self, e: &'a ast::Expr) {
        if e.span != self.at || self.found.is_some() {
            return;
        }
        self.found = match &e.kind {
            ast::ExprKind::Call { callee, .. } => match source_text(callee) {
                // What it is called on has no short form: `f(x).map(…)`.
                text if text.starts_with("the value") => match &callee.kind {
                    ast::ExprKind::Member { prop, .. } => Some(Written::Call(prop.name.clone())),
                    _ => None,
                },
                text => Some(Written::Call(text)),
            },
            ast::ExprKind::New { class, .. } => Some(Written::New(type_text(class))),
            ast::ExprKind::Binary {
                op:
                    ast::BinaryOp::Eq
                    | ast::BinaryOp::NotEq
                    | ast::BinaryOp::StrictEq
                    | ast::BinaryOp::StrictNotEq,
                ..
            } => Some(Written::Compared),
            _ => None,
        };
    }
}

impl Builder<'_, '_> {
    /// `e` as it is written; `None` for what has no name.
    fn written(&self, e: &hir::Expr) -> Option<Written> {
        let mut find = Find {
            at: e.span,
            found: None,
        };
        let module = self.cx.modules.iter().find(|m| m.file == e.span.file)?;
        visit::walk_module(&module.ast, &mut find);
        find.found
    }

    /// Is `e` a call that gives a `number` whatever type its variable is written with? One of
    /// `Math` gives an `f32` for `f32`s, and `Number(n)` is `n as f32`.
    pub(super) fn gives_number(&self, e: &hir::Expr) -> bool {
        let of_math = |name: &str| name.starts_with("Math.") || name == "Number";
        matches!(e.kind, H::Call { .. } | H::Cast(_))
            && matches!(self.written(e), Some(Written::Call(name)) if !of_math(&name))
    }

    /// Is `d` a function the program, or a package, declares?
    fn is_own(&self, d: DefId) -> bool {
        match self.cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) => !self.cx.modules.get(f.module).is_some_and(|m| m.is_std),
            _ => false,
        }
    }

    /// The error for `e`, whose value the graphics card has no form for, named as it is written;
    /// `None` when that says nothing more.
    pub(super) fn refuse_written(&mut self, e: &hir::Expr) -> Option<Reported> {
        let t = self.sub(e.ty);
        let written = self.written(e)?;
        let does = match (&e.kind, written) {
            (
                H::Call {
                    callee: Callee::Def(d, _),
                    ..
                },
                Written::Call(name),
            ) if self.is_own(*d) => {
                let what = self.type_text(t);
                let does = format!("calls `{name}`, whose result {what}");
                let note = self.type_note(t);
                return Some(self.refuse_with(&does, e.span, |d| with_note(d, note)));
            }
            (_, Written::Call(name)) => format!("calls `{name}`, which only the processor has"),
            (_, Written::New(name)) => {
                let does = format!("makes a `{name}`");
                let note = self.type_note(t);
                return Some(self.refuse_with(&does, e.span, |d| with_note(d, note)));
            }
            (_, Written::Compared) => {
                return Some(self.refuse_with("compares whole values", e.span, |d| {
                    d.with_note("compare the numbers in them")
                }))
            }
        };
        let is_f64 = matches!(self.cx.ty.kind(t), TyKind::Float(FloatTy::F64));
        let note = is_f64.then(|| "it gives a `number`, an `f64`".to_string());
        Some(self.refuse_with(&does, e.span, |d| with_note(d, note)))
    }
}

pub(super) fn with_note(d: Diagnostic, note: Option<String>) -> Diagnostic {
    match note {
        Some(note) => d.with_note(note),
        None => d,
    }
}
