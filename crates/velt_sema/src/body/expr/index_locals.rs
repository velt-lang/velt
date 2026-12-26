//! Which variables hold an `s[i]` (`str_index.rs`), and where: from their declaration or an
//! assignment up to the next one of another value, as far as what is written runs only after it.

use velt_syntax::ast;

use super::str_index::indexed_path;
use crate::body::FnCx;
use crate::hir::{self, LocalId};

/// Where a variable holds an `s[i]`: from one source offset to another.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    pub(super) lo: u32,
    pub(super) hi: u32,
    /// Up to where the one it holds is known to be inside its string (`body/inside.rs`).
    pub(super) inside: u32,
}

impl Held {
    /// One that holds it wherever it is read.
    pub(crate) const ALWAYS: Held = Held {
        lo: 0,
        hi: u32::MAX,
        inside: 0,
    };
}

impl crate::body::Frame {
    /// Does `l` hold an `s[i]` wherever it is read, also by a closure that runs later?
    pub(crate) fn always_index_read(&self, l: LocalId) -> bool {
        (self.index_reads.get(&l).into_iter().flatten())
            .any(|held| held.lo == 0 && held.hi == u32::MAX)
    }
}

impl FnCx<'_, '_> {
    /// Notes a variable `local` declared as `v` from `init` whose every value is an `s[i]`, or is one
    /// until the function assigns it something else (`Assigns::first_other`).
    pub(crate) fn note_index_local(
        &mut self,
        local: LocalId,
        v: &ast::VarDecl,
        init: Option<&hir::Expr>,
    ) {
        // (An earlier check of the function may have had another variable here.)
        self.f.index_reads.remove(&local);
        let str_ = self.cx.ty.str_;
        let Some(read) = init.filter(|h| self.only_missing(h) && !self.holds_group(h)) else {
            return;
        };
        if self.f.locals[local.0 as usize].ty != str_ {
            return;
        }
        let (ast::PatternKind::Ident(name), Some(e)) = (&v.pattern.kind, &v.init) else {
            return;
        };
        let until = match v.kind {
            ast::VarKind::Const => u32::MAX,
            ast::VarKind::Let if self.f.closure_assigned.contains_key(&name.name) => 0,
            ast::VarKind::Let => {
                let path = indexed_path(e).filter(|_| self.reads_plain_string(read));
                let assigns = self.f.assign_ends.get(&name.name);
                assigns.map_or(u32::MAX, |a| a.first_other(name.span.lo, path.as_deref()))
            }
            _ => 0,
        };
        if until > 0 {
            let assigns = self.f.assign_ends.get(&name.name);
            let inside = match self.known_inside(read) {
                true => assigns.map_or(u32::MAX, |a| a.first_any(name.span.lo)),
                false => 0,
            };
            let held = Held {
                lo: 0,
                hi: until,
                inside,
            };
            self.f.index_reads.insert(local, vec![held]);
        }
    }

    /// Notes the assignment, ending at `end`, of `v`, checked from `value`, to the variable
    /// `local`: where `v` is an `s[i]`, the variable holds it in what runs only after that, up to
    /// the first assignment of anything else.
    pub(super) fn note_index_assign(
        &mut self,
        local: LocalId,
        value: &ast::Expr,
        v: &hir::Expr,
        end: u32,
    ) {
        if !self.only_missing(v) || self.holds_group(v) || self.f.group_flags.contains_key(&local) {
            return;
        }
        let def = &self.f.locals[local.0 as usize];
        if def.ty != self.cx.ty.str_ || self.f.closure_assigned.contains_key(&def.name) {
            return;
        }
        let Some(assigns) = self.f.assign_ends.get(&def.name) else {
            return;
        };
        let Some(region) = assigns.region(end) else {
            return;
        };
        let path = indexed_path(value).filter(|_| self.reads_plain_string(v));
        let hi = match &path {
            // `""` is never another value of it.
            Some(p) if assigns.only_texts_and(p) => u32::MAX,
            _ => region.min(assigns.first_other(end, path.as_deref())),
        };
        let inside = match self.known_inside(v) {
            true => hi.min(assigns.first_any(end)),
            false => 0,
        };
        let held = Held {
            lo: end,
            hi,
            inside,
        };
        self.f.index_reads.entry(local).or_default().push(held);
    }
}
