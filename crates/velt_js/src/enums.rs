//! What an enum's members are, as far as the text says: a member that is a text is written
//! `E["A"] = "a"`, any other as a number, which its name is found by too.

use rustc_hash::FxHashMap;
use velt_syntax::ast::{self, BinaryOp, ExprKind as E, Lit};

/// The members of the module's enums, by the enum's name, and which are texts.
#[derive(Debug, Default)]
pub(crate) struct Enums<'a>(FxHashMap<&'a str, FxHashMap<&'a str, bool>>);

impl<'a> Enums<'a> {
    /// Adds an enum, or more members of one; whether each member of `e` is a text.
    pub fn add(&mut self, e: &'a ast::EnumDecl) -> Vec<bool> {
        let name = e.name.name.as_str();
        let mut texts = vec![];
        for v in &e.variants {
            let text = v
                .discriminant
                .as_ref()
                .is_some_and(|d| self.is_text(name, d));
            let members = self.0.entry(name).or_default();
            members.insert(&v.name.name, text);
            texts.push(text);
        }
        texts
    }

    pub fn has(&self, of: &str, member: &str) -> bool {
        self.member(of, member).is_some()
    }

    fn member(&self, of: &str, member: &str) -> Option<bool> {
        self.0.get(of)?.get(member).copied()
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
            E::Ident(i) => self.member(of, &i.name) == Some(true),
            E::Member { object, prop, .. } => {
                matches!(&object.kind, E::Ident(e) if self.member(&e.name, &prop.name) == Some(true))
            }
            _ => false,
        }
    }
}
