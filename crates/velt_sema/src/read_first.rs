//! The members a call through an `any` reads before its arguments (`hir::Program::read_first`).
//!
//! JavaScript reads `o.m` of `o.m(a())` before it calls `a`. Lowering finds and calls the member in one
//! step, after the arguments (velt_vir `any_call_field/first.rs`), which only a program tells that writes a
//! member of that name (`a` may replace it), has a getter of that name, or a proxy with a `get` trap:
//! there the calls of the name read it first, if they have an argument that runs code.
//!
//! A write in a module's own code, outside every function, runs once, and not while an argument is
//! evaluated, unless it is in one or the argument waits ([`ReadFirst::Waits`]). A constructor's write
//! to a field of the object it makes replaces the member of no other object.

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::{ast, visit};

use crate::ctx::Ctx;
use crate::hir::{DefId, DynMember, DynMemberKind, ReadFirst};
use crate::object_copies::Write;

/// May the argument `e` run code, which may replace a member?
pub(crate) fn may_run_code(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &e.kind {
        E::Lit(_) | E::Ident(_) | E::NumArray(_) | E::Arrow { .. } | E::Function(_) => false,
        E::Array(parts) => parts.iter().any(may_run_code),
        _ => true,
    }
}

/// Is `w` a write of the program's own code to a member that a call reads first, if its name is that or
/// known only at run time?
fn replaces(cx: &Ctx, w: &Write) -> bool {
    (w.name.is_empty() || cx.method_facts.call_first.contains(&w.name))
        && !(cx.modules.iter()).any(|m| m.is_std && m.file == w.span.file)
}

/// Does the program read one of the members `names` first, as far as its bodies are checked?
pub(crate) fn reads_one(cx: &Ctx, names: &FxHashSet<String>) -> bool {
    let first = &cx.method_facts.call_first;
    let mut writes = cx.object_copies.writes.iter();
    names.iter().any(|n| first.contains(n))
        && writes.any(|w| (w.name.is_empty() || names.contains(&w.name)) && replaces(cx, w))
}

/// Notes the names of those members that the program writes, once its bodies are checked, with when.
pub(crate) fn note_written(cx: &mut Ctx, writes: &[Write]) {
    let writes: Vec<&Write> = writes.iter().filter(|w| replaces(cx, w)).collect();
    let mut outside = writes.clone();
    if !writes.is_empty() {
        let places = Places::of(cx);
        outside.retain(|w| !places.runs(w.span));
        let made = |w: &&&Write| !places.made.contains(&w.span);
        let run = writes.iter().filter(made).filter(|w| places.runs(w.span));
        cx.method_facts.written = run.map(|w| w.name.clone()).collect();
    }
    cx.method_facts.written_outside = outside.iter().map(|w| w.name.clone()).collect();
}

/// Where the program's own code runs, as far as it matters for a write there.
#[derive(Default)]
struct Places<'a> {
    /// The functions that hold a module's own statements (`crate::module_scripts`).
    outside: Vec<&'a ast::FnDecl>,
    /// The bodies of functions, the values of a class's fields, and the arguments of calls.
    run: Vec<Span>,
    /// The fields a constructor's own statements assign to `this`.
    made: FxHashSet<Span>,
}

impl<'a> Places<'a> {
    fn of(cx: &'a Ctx) -> Places<'a> {
        let mut places = Places::default();
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            places.outside.extend(crate::module_scripts::script_fns(m));
            visit::walk_module(&m.ast, &mut places);
        }
        places
    }

    /// May the write at `at` be run while an argument is evaluated?
    fn runs(&self, at: Span) -> bool {
        let holds = |s: &Span| s.file == at.file && s.lo <= at.lo && at.hi <= s.hi;
        self.run.iter().any(holds)
    }
}

impl<'a> visit::Visit<'a> for Places<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        let (ast::ItemKind::Class(t) | ast::ItemKind::Struct(t)) = &item.kind else {
            return;
        };
        let values = t.fields.iter().filter_map(|f| f.default.as_ref());
        self.run.extend(values.map(|v| v.span));
        for s in t.constructor.iter().flat_map(|c| &c.body.stmts) {
            let ast::StmtKind::Expr(e) = &s.kind else {
                continue;
            };
            let ast::ExprKind::Assign { target, .. } = &e.kind else {
                continue;
            };
            if let ast::ExprKind::Member { object, prop, .. } = &target.kind {
                if matches!(object.kind, ast::ExprKind::This) {
                    self.made.insert(prop.span);
                }
            }
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        if self.outside.iter().any(|f| std::ptr::eq(&f.sig, sig)) {
            return;
        }
        self.run.push(body.span);
        let values = sig.params.iter().filter_map(|p| p.default.as_ref());
        self.run.extend(values.map(|v| v.span));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => self.run.push(e.span),
            ast::ExprKind::Call { args, .. } | ast::ExprKind::New { args, .. } => {
                self.run.extend(args.iter().map(|a| a.span));
            }
            _ => {}
        }
    }
}

/// Those of `calls`, the names the program calls through an `any`, that are read first (module docs), with
/// when.
pub(crate) fn names<'a>(
    cx: &mut Ctx,
    calls: &[String],
    members: Option<impl Iterator<Item = (&'a DefId, &'a Vec<DynMember>)>>,
) -> Vec<(String, ReadFirst)> {
    let Some(members) = members.filter(|_| !cx.method_facts.call_first.is_empty()) else {
        return vec![];
    };
    let first = std::mem::take(&mut cx.method_facts.call_first);
    let written = std::mem::take(&mut cx.method_facts.written);
    let outside = std::mem::take(&mut cx.method_facts.written_outside);
    let traps = crate::body::expr::proxy_field_errors::has_get_traps(cx);
    let getters: FxHashSet<&str> = (members.flat_map(|(_, m)| m))
        .filter(|m| m.kind == DynMemberKind::Getter)
        .map(|m| m.name.as_str())
        .collect();
    let names = |of: &BTreeSet<String>, n: &str| of.contains("") || of.contains(n);
    let when = |n: &String| match () {
        () if traps || getters.contains(n.as_str()) => Some(ReadFirst::Given),
        () if names(&written, n) => Some(ReadFirst::Runs),
        () if names(&outside, n) => Some(ReadFirst::Waits),
        () => None,
    };
    let mut out: Vec<(String, ReadFirst)> = (calls.iter().filter(|n| first.contains(*n)))
        .filter_map(|n| Some((n.clone(), when(n)?)))
        .collect();
    out.sort_unstable();
    out
}
