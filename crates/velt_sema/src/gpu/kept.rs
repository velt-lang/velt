//! An element of a buffer that a `const` holds, and that is only written back whole or read number by
//! number, stays in the form it has in memory: `const a = xs[i]; xs[i] = xs[j]; xs[j] = a`. As a value
//! it would be changed over once to be read and once more to be written.

use rustc_hash::FxHashMap;

use super::ir::{visit_stmts, Expr, Form, Lit, Program, Stmt, StmtKind, Ty, Var, VarId, Visit};

/// Leaves the variables of `body`, a function's, for which that holds in their form in memory.
pub(super) fn keep(program: &Program, vars: &mut [Var], body: &mut [Stmt]) {
    let mut found = Found {
        program,
        vars,
        forms: FxHashMap::default(),
        uses: FxHashMap::default(),
    };
    visit_stmts(body, &mut found);
    let Found {
        mut forms, uses, ..
    } = found;
    forms.retain(|v, _| uses.get(v).is_some_and(|u| u.all == u.lying));
    if forms.is_empty() {
        return;
    }
    for (v, form) in &forms {
        vars[v.0].form = Some(*form);
    }
    leave(body, &forms);
}

#[derive(Default)]
struct Count {
    all: u32,
    /// Those that take it as it lies in memory.
    lying: u32,
}

struct Found<'a> {
    program: &'a Program,
    vars: &'a [Var],
    /// The variables that hold an element, each declared before it is used, and its form.
    forms: FxHashMap<VarId, Form>,
    uses: FxHashMap<VarId, Count>,
}

impl Found<'_> {
    /// The variable that `e`, one or a field of it, is read from, and what `e` is in memory.
    fn lies(&self, e: &Expr) -> Option<(VarId, Option<Form>)> {
        match e {
            Expr::Var(v) => Some((*v, Some(*self.forms.get(v)?))),
            Expr::Field(x, s, k) => {
                let (v, form) = self.lies(x)?;
                let ty = self.program.structs[s.0].fields[*k as usize].1;
                let form =
                    form.and_then(|f| self.program.field_form(Ty::Struct(*s), *k as usize, ty, f));
                Some((v, form))
            }
            _ => None,
        }
    }

    fn count(&mut self, v: Option<VarId>) {
        if let Some(v) = v {
            self.uses.entry(v).or_default().lying += 1;
        }
    }
}

impl Visit for Found<'_> {
    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Var(v) => self.uses.entry(*v).or_default().all += 1,
            Expr::Field(_, s, k) => {
                let (_, ty) = &self.program.structs[s.0].fields[*k as usize];
                if !ty.has_fields() {
                    self.count(self.lies(e).map(|(v, _)| v));
                }
            }
            Expr::Part(x, _, 1) => self.count(self.lies(x).map(|(v, _)| v)),
            _ => {}
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let(v, Some(Expr::Load(Ty::Struct(_), form, _)))
                if !self.vars[v.0].mutable =>
            {
                self.forms.insert(*v, *form);
            }
            StmtKind::Assign(_, None, Expr::Store(_, form, x)) => {
                let same = self.lies(x).filter(|(_, f)| *f == Some(*form));
                self.count(same.map(|(v, _)| v));
            }
            _ => {}
        }
    }
}

/// Takes the conversions of the variables in `forms` out of `body`.
fn leave(body: &mut [Stmt], forms: &FxHashMap<VarId, Form>) {
    for s in body {
        match &mut s.kind {
            StmtKind::Let(v, Some(e)) if forms.contains_key(v) => bare(e),
            StmtKind::Assign(_, None, e) => {
                if matches!(&*e, Expr::Store(.., x) if holds(x, forms)) {
                    bare(e);
                }
            }
            StmtKind::If(_, a, b) => {
                leave(a, forms);
                leave(b, forms);
            }
            StmtKind::Loop(l) => {
                leave(l.init.as_mut_slice(), forms);
                leave(&mut l.before, forms);
                leave(&mut l.body, forms);
                leave(&mut l.step, forms);
            }
            StmtKind::Switch(_, cases, other) => {
                cases.iter_mut().for_each(|c| leave(&mut c.body, forms));
                leave(other, forms);
            }
            _ => {}
        }
    }
}

/// Is `e` one of the variables, or a field of one?
fn holds(e: &Expr, forms: &FxHashMap<VarId, Form>) -> bool {
    match e {
        Expr::Var(v) => forms.contains_key(v),
        Expr::Field(x, ..) => holds(x, forms),
        _ => false,
    }
}

/// `e` without the conversion around it.
fn bare(e: &mut Expr) {
    if let Expr::Load(.., x) | Expr::Store(.., x) = e {
        *e = std::mem::replace(x, Expr::Lit(Lit::Bool(false)));
    }
}
