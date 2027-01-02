//! What an enum's members are, as far as the text says: a member that is a text is written
//! `E["A"] = "a"`, any other as a number, which its name is found by too.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, BinaryOp, ExprKind as E, Lit};

use crate::cuts::is_statements;

/// The members of the module's enums, by the enum's name, and which are texts.
#[derive(Debug, Default)]
pub(crate) struct Enums<'a> {
    members: FxHashMap<&'a str, FxHashMap<&'a str, bool>>,
    /// The module's constants that are texts, which a member may name.
    consts: FxHashSet<&'a str>,
}

impl<'a> Enums<'a> {
    pub fn new(module: &'a ast::Module) -> Self {
        let mut enums = Enums::default();
        for item in &module.items {
            match &item.kind {
                ast::ItemKind::Var(v) => enums.constant(v),
                ast::ItemKind::Function(f) if is_statements(&f.sig, &f.body) => {
                    for s in &f.body.stmts {
                        if let ast::StmtKind::Var(v) = &s.kind {
                            enums.constant(v);
                        }
                    }
                }
                _ => {}
            }
        }
        enums
    }

    fn constant(&mut self, v: &'a ast::VarDecl) {
        if let (ast::VarKind::Const, ast::PatternKind::Ident(i), Some(init)) =
            (v.kind, &v.pattern.kind, &v.init)
        {
            if v.ty.is_none() && self.is_text("", init) {
                self.consts.insert(&i.name);
            }
        }
    }

    /// Adds an enum, or more members of one; whether each member of `e` is a text.
    pub fn add(&mut self, e: &'a ast::EnumDecl) -> Vec<bool> {
        let name = e.name.name.as_str();
        let mut texts = vec![];
        for v in &e.variants {
            let text = v
                .discriminant
                .as_ref()
                .is_some_and(|d| self.is_text(name, d));
            let members = self.members.entry(name).or_default();
            members.insert(&v.name.name, text);
            texts.push(text);
        }
        texts
    }

    pub fn has(&self, of: &str, member: &str) -> bool {
        self.member(of, member).is_some()
    }

    fn member(&self, of: &str, member: &str) -> Option<bool> {
        self.members.get(of)?.get(member).copied()
    }

    /// Is `x`, in the enum `of`, a text? What a call gives is not told, as in TypeScript.
    fn is_text(&self, of: &str, x: &ast::Expr) -> bool {
        match &x.kind {
            E::Lit(Lit::Str(_)) | E::Template { .. } => true,
            E::Paren(x) => self.is_text(of, x),
            E::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => self.is_text(of, lhs) || self.is_text(of, rhs),
            E::Ident(i) => match self.member(of, &i.name) {
                Some(text) => text,
                None => self.consts.contains(i.name.as_str()),
            },
            E::Member { object, prop, .. } => {
                matches!(&object.kind, E::Ident(e) if self.member(&e.name, &prop.name) == Some(true))
            }
            _ => false,
        }
    }
}
