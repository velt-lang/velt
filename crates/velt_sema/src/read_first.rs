//! The members a call through an `any` reads before its arguments (`hir::Program::read_first`).
//!
//! JavaScript reads `o.m` of `o.m(a())` before it calls `a`. Lowering finds and calls the member in one
//! step, after the arguments (velt_vir `any_call_first.rs`), which only a program tells that writes a
//! member of that name (`a` may replace it), has a getter of that name, or a proxy with a `get` trap:
//! there the calls of the name read it first, if they have an argument that runs code.

use rustc_hash::FxHashSet;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{DefId, DynMember, DynMemberKind};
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

/// Notes the names of those members that the program writes, once its bodies are checked.
pub(crate) fn note_written(cx: &mut Ctx, writes: &[Write]) {
    let written = writes.iter().filter(|w| replaces(cx, w));
    let written = written.map(|w| w.name.clone()).collect();
    cx.method_facts.written = written;
}

/// Those of `calls`, the names the program calls through an `any`, that are read first (module docs).
pub(crate) fn names<'a>(
    cx: &mut Ctx,
    calls: &[String],
    members: Option<impl Iterator<Item = (&'a DefId, &'a Vec<DynMember>)>>,
) -> Vec<String> {
    let Some(members) = members.filter(|_| !cx.method_facts.call_first.is_empty()) else {
        return vec![];
    };
    let first = std::mem::take(&mut cx.method_facts.call_first);
    let mut out: Vec<String> = (calls.iter().filter(|n| first.contains(*n)))
        .cloned()
        .collect();
    out.sort_unstable();
    let written = std::mem::take(&mut cx.method_facts.written);
    if written.contains("") || crate::body::expr::proxy_field_errors::has_get_traps(cx) {
        return out;
    }
    let getters: FxHashSet<&str> = (members.flat_map(|(_, m)| m))
        .filter(|m| m.kind == DynMemberKind::Getter)
        .map(|m| m.name.as_str())
        .collect();
    out.retain(|n| written.contains(n) || getters.contains(n.as_str()));
    out
}
