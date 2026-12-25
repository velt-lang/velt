//! The functions in object literals whose callers leave out a parameter written with only a default
//! (`const tools = { tag(x: number, s = "z") { … } }; tools.tag(1)`), and the arrows held as values
//! whose callers leave out one with a default (`const g = add; g(1)`, #6766). TypeScript types that
//! parameter `s?: string`; with it a `string | undefined`, the function no longer is a `(x: number,
//! s: string) => …`, which the program may use it as. So it is a `string` until the program needs the
//! other: each such function is noted ([`Ctx::defaults_left_out`]), and so is each call and each
//! conversion that would fit if it could be left out. When a check ends with errors and some of them
//! ask, the program is checked once more with the functions they ask for taking calls without it
//! (a round of [`super::kept_literals`]). A program without errors is checked as if this were not
//! here.

use velt_common::Span;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// This round's functions (module docs).
#[derive(Clone, Default)]
pub(crate) struct LeftOut {
    /// The functions whose defaulted parameters may be left out.
    pub(super) taken: Vec<Span>,
    candidates: Vec<Candidate>,
    asked: Vec<Ask>,
}

/// A function whose parameters from `first` on may all be left out.
#[derive(Clone)]
struct Candidate {
    at: Span,
    params: usize,
    first: usize,
}

/// A function of `params` parameters is used as one whose callers give `given` arguments.
#[derive(Clone, PartialEq)]
struct Ask {
    params: usize,
    given: usize,
}

crate::units::codec::structs! {
    LeftOut { taken, candidates, asked, }
    Candidate { at, params, first, }
    Ask { params, given, }
}

impl LeftOut {
    /// A round in which callers may leave out the defaulted parameters of the functions `taken`.
    pub(super) fn assuming(taken: Vec<Span>) -> LeftOut {
        LeftOut {
            taken,
            ..LeftOut::default()
        }
    }

    /// The functions the errors of this round ask for.
    pub(super) fn chosen(&self) -> Vec<Span> {
        let mut out: Vec<Span> = vec![];
        for c in &self.candidates {
            let asks = |a: &Ask| a.params == c.params && c.first <= a.given;
            if !out.contains(&c.at) && self.asked.iter().any(asks) {
                out.push(c.at);
            }
        }
        out
    }
}

impl Ctx<'_> {
    /// The function at `at`, of `params` parameters, has defaults alone to say the types of some
    /// of them, and every one from `first` on may be left out. May its callers, in this round?
    pub(crate) fn defaults_left_out(&mut self, at: Span, params: usize, first: usize) -> bool {
        let l = &mut self.objects.kept_literals.left_out;
        if l.taken.contains(&at) {
            return true;
        }
        if l.taken.is_empty() {
            l.candidates.push(Candidate { at, params, first });
        }
        false
    }

    /// [`Self::defaults_left_out`] of an arrow at `at` with parameters `params`: `false` too where
    /// none of the last ones has a default.
    pub(crate) fn arrow_defaults_left_out(&mut self, at: Span, params: &[ast::ArrowParam]) -> bool {
        let given = |p: &ast::ArrowParam| p.default.is_none() && !p.optional && !p.rest;
        let first = params.iter().rposition(given).map_or(0, |i| i + 1);
        let defaults = (params[first..].iter()).any(|p| p.default.is_some() && !p.optional);
        defaults && self.defaults_left_out(at, params.len(), first)
    }

    /// A function of `params` parameters is called with `given` arguments.
    pub(crate) fn ask_left_out(&mut self, params: usize, given: usize) {
        let asked = &mut self.objects.kept_literals.left_out.asked;
        let ask = Ask { params, given };
        if given < params && !asked.contains(&ask) {
            asked.push(ask);
        }
    }

    /// A `found` does not convert to `expected`: noted where a function in it would fit if its
    /// callers could leave a parameter out (`log(m: string, n?: number)` of an interface, or
    /// `log(m: string)`, for `{ log(m: string, n = 1) { … } }`).
    pub(crate) fn ask_defaults(&mut self, expected: TyId, found: TyId) {
        if self.objects.kept_literals.left_out.candidates.is_empty() {
            return;
        }
        let expected = self.ty.core(expected).unwrap_or(expected);
        let expected = self.ty.opt_payload(expected).unwrap_or(expected);
        let TyKind::Adt(d, _) = *self.ty.kind(found) else {
            return self.ask_fn_defaults(expected, found);
        };
        let fields: Vec<(String, TyId)> = match self.adt(d) {
            Some(a) => a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
            None => return,
        };
        match *self.ty.kind(expected) {
            TyKind::Dyn(i, ref args) => {
                let mut full = args.clone();
                full.push(found);
                let methods = self.iface(i).map_or_else(Vec::new, |i| i.methods.clone());
                for m in methods.iter().filter(|m| !m.is_getter) {
                    if let Some((_, f)) = fields.iter().find(|(n, _)| *n == m.name) {
                        let params = m.params.iter().map(|p| self.subst(p.ty, &full)).collect();
                        self.ask_params(params, *f);
                    }
                }
            }
            TyKind::Adt(e, _) => {
                let wanted: Vec<(String, TyId)> = match self.adt(e) {
                    Some(a) => a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
                    None => return,
                };
                for (n, w) in wanted {
                    if let Some((_, f)) = fields.iter().find(|(m, _)| *m == n) {
                        self.ask_fn_defaults(w, *f);
                    }
                }
            }
            _ => {}
        }
    }

    /// [`Self::ask_defaults`] for a function type `found` where `expected` is.
    fn ask_fn_defaults(&mut self, expected: TyId, found: TyId) {
        if let TyKind::FnPtr { params, .. } = self.ty.kind(expected) {
            self.ask_params(params.clone(), found);
        }
    }

    /// The function `found` is called with arguments of the types `given`, which may be
    /// `undefined` where its parameter may not.
    fn ask_params(&mut self, given: Vec<TyId>, found: TyId) {
        let TyKind::FnPtr { params, .. } = self.ty.kind(found).clone() else {
            return;
        };
        let undefined = |cx: &Self, t: TyId| cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined());
        let sure = (params.iter().zip(&given))
            .take_while(|(p, g)| !undefined(self, **g) || undefined(self, **p))
            .count();
        self.ask_left_out(params.len(), sure);
    }
}
