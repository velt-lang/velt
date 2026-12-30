//! Where a string held as `any` converts to an object type with its `length` ([`super::lists`],
//! `s as { length: number }`, #5410). The result is a new object with the string's `length`. A
//! string never changes, so nothing goes stale, but what looks at the object itself would tell the
//! two apart: `typeof`, `===`, `JSON.stringify`, `console.log`, a write of its `length`. So a
//! string converts only where the program does nothing with the result but read members of it:
//!
//! - it reads one at once (`(s as { length: number }).length`);
//! - it is a variable's first value, every use of which reads a member;
//! - it is the argument of a function called by name, whose parameter is used so.
//!
//! And only at a type whose other members, all optional, are none a string has (`at`, `trim`, `0`).
//! Anywhere else the conversion stops the program with a `TypeError`, as one of a number does. So does
//! any at a type whose values the program spreads (`{ ...v }`, `const { ...r } = v`): the copy is made
//! of reads, but a string's has its characters.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::lists::converted;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, Stmt, StmtKind,
    TyId, TyKind,
};
use crate::js_protos::{OBJECT_PROTO, STRING_PROTO};
use crate::visit_ref::{self as visit, Visit};

/// What one body does with the values of its variables, and where it converts strings.
#[derive(Default)]
struct Body<'c, 'a> {
    cx: Option<&'c Ctx<'a>>,
    /// The variables used for more than reading a member, those a closure holds included.
    used: FxHashSet<LocalId>,
    /// The places written, and the values a member is read of, by address.
    written: FxHashSet<*const Expr>,
    read: FxHashSet<*const Expr>,
    /// The conversions whose value a variable holds first, and those given to a parameter (by its
    /// place) of a function called by name.
    held: Vec<(LocalId, Span)>,
    passed: Vec<(DefId, usize, Span)>,
    /// The conversions a member is read of at once.
    sites: Vec<Span>,
}

/// Has a string, besides its `length`, a member `name`: a method, one of every object's, or a
/// character?
fn string_has(name: &str) -> bool {
    STRING_PROTO.contains(&name) || OBJECT_PROTO.contains(&name) || name.parse::<u32>().is_ok()
}

impl Body<'_, '_> {
    /// The value converted, when `e` is a conversion of a dynamic value to a type with a `length`.
    fn conversion(&self, e: &Expr) -> Option<Span> {
        let E::Call { callee, args } = &e.kind else {
            return None;
        };
        let to = matches!(callee, Callee::Intrinsic(Intrinsic::AnyTo));
        let cx = self.cx.filter(|_| to)?;
        let t = cx.list_view_type(e.ty)?;
        // Another member the type names must be one no string has: `undefined`, as Node reads it.
        let TyKind::Adt(d, _) = cx.ty.kind(t) else {
            return None;
        };
        if cx.adt(*d)?.fields.iter().any(|f| string_has(&f.name)) {
            return None;
        }
        // A copy of its members is made of reads: `{ ...v }` of a string has its characters.
        let copied = |&s: &TyId| cx.present(s) == t;
        if cx.object_impls.views.spreads.iter().any(copied) {
            return None;
        }
        args.first().map(|a| a.span).filter(|&s| s != Span::DUMMY)
    }
}

impl Visit for Body<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let StmtKind::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            let site = self.conversion(e);
            self.held.extend(site.map(|s| (*local, s)));
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                self.written.insert(std::ptr::from_ref(&**place));
            }
            E::Field { base, .. } if !self.written.contains(&std::ptr::from_ref(e)) => {
                let of = converted(base);
                self.read.insert(std::ptr::from_ref(of));
                let site = self.conversion(of);
                self.sites.extend(site);
            }
            E::Local(l, _) if !self.read.contains(&std::ptr::from_ref(e)) => {
                self.used.insert(*l);
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => {
                for (i, a) in args.iter().enumerate() {
                    let site = self.conversion(a);
                    self.passed.extend(site.map(|s| (*d, i, s)));
                }
            }
            E::Closure(d) => {
                let defs = self.cx.map(|cx| &cx.defs);
                if let Some(Some(Def::Fn(f))) = defs.and_then(|x| x.get(d.0 as usize)) {
                    self.used.extend(f.captures.iter().map(|c| c.outer));
                }
            }
            _ => {}
        }
    }

    fn pat(&mut self, _p: &Pat) {}
}

impl Ctx<'_> {
    /// The conversions of dynamic values that take a string (module docs), by the span of the value
    /// converted, in order. A program that converts none to such a type isn't looked at.
    pub(crate) fn string_sites(&self) -> Vec<Span> {
        if self.object_impls.views.casts.is_empty() {
            return vec![];
        }
        let mut sites = vec![];
        let mut passed: Vec<(DefId, usize, Span)> = vec![];
        for i in 0..self.defs.len() {
            // Asked before a definition is read: reading one of std's unit decodes it.
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            match &self.defs[i] {
                Some(Def::Fn(f)) => {
                    let b = self.uses(&f.body.block);
                    let held = b.held.iter().filter(|(l, _)| !b.used.contains(l));
                    sites.extend(held.map(|&(_, s)| s));
                    sites.extend(b.sites);
                    passed.extend(b.passed);
                }
                Some(Def::Global(g)) => {
                    let mut b = self.body();
                    visit::expr(&g.init, &mut b);
                    sites.extend(b.sites);
                    passed.extend(b.passed);
                }
                _ => {}
            }
        }
        let mut reads: FxHashMap<(DefId, usize), bool> = FxHashMap::default();
        for (d, i, s) in passed {
            let only = *(reads.entry((d, i))).or_insert_with(|| self.param_only_read(d, i));
            sites.extend(only.then_some(s));
        }
        sites.sort_unstable_by_key(|s| (s.file.0, s.lo, s.hi));
        sites.dedup();
        sites
    }

    fn body(&self) -> Body<'_, '_> {
        Body {
            cx: Some(self),
            ..Body::default()
        }
    }

    fn uses(&self, block: &Block) -> Body<'_, '_> {
        let mut b = self.body();
        visit::block(block, &mut b);
        b
    }

    /// Does the function `d` of the program only read members of its parameter `i`?
    fn param_only_read(&self, d: DefId, i: usize) -> bool {
        let f: &FnDef = match self.defs.get(d.0 as usize).and_then(|x| x.as_ref()) {
            Some(Def::Fn(f)) if !std_def(self, d) => f,
            _ => return false,
        };
        let Some(l) = f.params.get(i).map(|p| p.local) else {
            return false;
        };
        !self.uses(&f.body.block).used.contains(&l)
    }
}
