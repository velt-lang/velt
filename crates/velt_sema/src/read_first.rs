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

/// Is `w` a write of the program's own code?
fn is_own(cx: &Ctx, w: &Write) -> bool {
    !(cx.modules.iter()).any(|m| m.is_std && m.file == w.span.file)
}

/// Does the program read one of the members `names` first, as far as its bodies are checked?
pub(crate) fn reads_one(cx: &mut Ctx, names: &FxHashSet<String>) -> bool {
    let first = &cx.method_facts.call_first;
    if !names.iter().any(|n| first.contains(n)) {
        return false;
    }
    let one = |n: &str| n.is_empty() || names.contains(n);
    let mut writes = cx.object_copies.writes.iter();
    if writes.any(|w| one(&w.name) && is_own(cx, w)) {
        return true;
    }
    cx.own_places().writes.iter().any(|(n, _)| one(n))
}

/// Notes the names of those members that the program writes, once its bodies are checked, with when.
pub(crate) fn note_written(cx: &mut Ctx, writes: &[Write]) {
    let (mut run, mut outside) = (BTreeSet::new(), BTreeSet::new());
    if !cx.method_facts.call_first.is_empty() {
        let places = cx.own_places();
        let own = writes.iter().filter(|w| is_own(cx, w));
        let own = own.map(|w| (w.name.as_str(), w.span));
        let written = places.writes.iter().map(|(n, at)| (n.as_str(), *at));
        for (name, at) in own.chain(written) {
            let read = name.is_empty() || cx.method_facts.call_first.contains(name);
            if !read || places.made.contains(&at) {
                continue;
            }
            match places.runs(at) {
                true => run.insert(name.to_string()),
                false => outside.insert(name.to_string()),
            };
        }
    }
    cx.method_facts.written = run;
    cx.method_facts.written_outside = outside;
}

/// Where the program's own code runs, as far as it matters for a write there. One walk of the program's
/// syntax, made when it is first asked for and kept with the check's other answers of the source
/// (`crate::source_facts`).
#[derive(Default)]
pub(crate) struct Places {
    /// The bodies of the functions that hold a module's own statements (`crate::module_scripts`).
    outside: FxHashSet<Span>,
    /// The bodies of functions, the values of a class's fields, and the arguments of calls.
    run: Vec<Span>,
    /// The fields a constructor's own statements assign to `this`.
    made: FxHashSet<Span>,
    /// The members the code writes by name, of a value of any type (a class's field and a static one are no
    /// [`Write`]), and those it defines (`Object.defineProperty`); empty for a name not written there.
    writes: Vec<(String, Span)>,
}

impl Places {
    pub(crate) fn of(cx: &Ctx) -> Places {
        let mut places = Places::default();
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            let own = crate::module_scripts::script_fns(m).into_iter();
            places.outside.extend(own.map(|f| f.body.span));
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

/// The functions that give an object members, each with the argument that names them: a key, or an object
/// with the members.
const DEFINERS: [(&str, bool); 4] = [
    ("defineProperty", true),
    ("set", true),
    ("defineProperties", false),
    ("assign", false),
];

impl Places {
    /// The members that `target` of an assignment names, also within a pattern (`[o.m, x] = …`).
    fn targets(&mut self, target: &ast::Expr) {
        struct Members<'p>(&'p mut Places);
        impl<'a> visit::Visit<'a> for Members<'_> {
            fn expr(&mut self, e: &'a ast::Expr) {
                match &e.kind {
                    ast::ExprKind::Member { prop, .. } => {
                        self.0.writes.push((prop.name.to_string(), prop.span));
                    }
                    ast::ExprKind::Index { index, .. } => {
                        if let ast::ExprKind::Lit(ast::Lit::Str(name)) = &index.kind {
                            self.0.writes.push((name.to_string(), e.span));
                        }
                    }
                    _ => {}
                }
            }
        }
        visit::walk_expr(target, &mut Members(self));
    }

    /// The members a call of `Object.defineProperty` and its like gives an object.
    fn defined(&mut self, callee: &ast::Expr, args: &[ast::Expr], at: Span) {
        let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
            return;
        };
        let of = |name: &str| matches!(&object.kind, ast::ExprKind::Ident(n) if n.name == name);
        let definer = DEFINERS.iter().find(|d| d.0 == prop.name);
        let Some((_, key)) = definer.filter(|_| of("Object") || of("Reflect")) else {
            return;
        };
        for a in args.iter().skip(1).take(if *key { 1 } else { usize::MAX }) {
            match &a.kind {
                ast::ExprKind::Lit(ast::Lit::Str(name)) if *key => {
                    self.writes.push((name.to_string(), at));
                }
                ast::ExprKind::Object(props) if !*key => {
                    self.writes.extend(props.iter().map(|p| match p {
                        ast::ObjectProp::KeyValue(n, _) | ast::ObjectProp::Shorthand(n) => {
                            (n.name.to_string(), at)
                        }
                        _ => (String::new(), at),
                    }));
                }
                _ => self.writes.push((String::new(), at)),
            }
        }
    }

    /// The code in the pattern of a parameter, which runs with the function.
    fn pattern(&mut self, p: Option<&ast::Pattern>) {
        if let Some(p) = p {
            self.run.push(p.span);
            visit::walk_pattern(p, self);
        }
    }
}

impl<'a> visit::Visit<'a> for Places {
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
        if self.outside.contains(&body.span) {
            return;
        }
        self.run.push(body.span);
        let values = sig.params.iter().filter_map(|p| p.default.as_ref());
        self.run.extend(values.map(|v| v.span));
        for p in &sig.params {
            self.pattern(p.pattern.as_deref());
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        visit::walk_pattern(&v.pattern, self);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::ForOf { pattern, .. } = &s.kind {
            visit::walk_pattern(pattern, self);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Arrow { params, .. } => {
                self.run.push(e.span);
                for p in params {
                    self.pattern(p.pattern.as_deref());
                    if let Some(value) = &p.default {
                        visit::walk_expr(value, self);
                    }
                }
            }
            ast::ExprKind::Function(_) => self.run.push(e.span),
            ast::ExprKind::Call { callee, args, .. } => {
                self.run.extend(args.iter().map(|a| a.span));
                self.defined(callee, args, e.span);
            }
            ast::ExprKind::New { args, .. } => self.run.extend(args.iter().map(|a| a.span)),
            ast::ExprKind::Assign { target, .. } => self.targets(target),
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
