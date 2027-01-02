//! The std identity oracle (#2943 phase 0): a hash per checked std definition that is the same
//! in every program exactly when the definition's checked form is. Separate compilation needs
//! std's checked form to depend on std alone; comparing these hashes between `velt check --std`
//! and the programs that use std finds every definition that still depends on its program.
//!
//! A definition is hashed from its checked HIR's debug form, with what differs between two checks
//! of the same code made canonical: a `DefId` becomes the definition's name, a `TyId` the hash of
//! its type by structure ([`Hashing::ty`]), an implementation's index the implementation it names,
//! and a source position (`Span`) is left out (a file's
//! number depends on load order; positions inside std don't change between programs). Two hashes
//! are kept: the interface ([`Hashing::function`]: what callers see) and the whole definition, so
//! a report can tell a changed summary from a changed body.

use rustc_hash::FxHashMap;

use super::hashing::{finish, Hashing};
use super::types::Named;
use crate::hir::{self, Def, DefId, TyId};

/// One checked std definition: its name, its interface hash (functions only, else 0) and the hash
/// of its whole checked form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StdDef {
    pub name: String,
    pub interface: u64,
    pub whole: u64,
}

/// Is `name` a definition the oracle compares: one of std, or every one with `VELT_STD_SUMMARY_ALL`
/// (packages: what of their checked form depends on the program that imports them, #7066).
fn counted(name: &str) -> bool {
    name.starts_with("std/") || std::env::var_os("VELT_STD_SUMMARY_ALL").is_some()
}

/// The checked std definitions of `p` (by the `std/` prefix of their names), sorted by name. A
/// function lazy std left unchecked is not one.
pub fn std_defs(p: &hir::Program) -> Vec<StdDef> {
    let mut h = Hashing::new(p);
    let mut out = Vec::new();
    for (i, d) in p.defs.iter().enumerate() {
        let id = DefId(i as u32);
        let name = h.name(id);
        // The program's glue (`Program::glue_bodies`) is the same in no two programs, by design.
        if !counted(name) || p.unchecked.contains(&id) || p.glue_bodies.contains(&id) {
            continue;
        }
        let interface = match d {
            Def::Fn(f) => h.function(id, f),
            _ => 0,
        };
        let text = canonical(&mut h, &format!("{d:?}"));
        out.push(StdDef {
            name: name.to_string(),
            interface,
            whole: finish(text),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The canonical form [`std_defs`] hashes, of the checked std definitions whose names contain `part`
/// (`VELT_STD_SUMMARY_SHOW`): to see why one differs between two programs.
pub fn std_def_texts(p: &hir::Program, part: &str) -> Vec<(String, String)> {
    let mut h = Hashing::new(p);
    let mut out = Vec::new();
    for (i, d) in p.defs.iter().enumerate() {
        let id = DefId(i as u32);
        let name = h.name(id);
        if counted(name) && name.contains(part) && !p.unchecked.contains(&id) {
            // The hashed (one-line) form, a field per line, to compare with `diff`.
            let mut text = canonical(&mut h, &format!("{d:?}")).replace(", ", ",\n");
            text.push_str(&format!(
                "\nbeside: changes_held {} runs_code {} lock_free {} kept {} fresh {} wraps {} cpu {}\n",
                p.changes_held.contains(&id),
                p.runs_code.contains(&id),
                p.lock_free_callbacks.contains(&id),
                p.kept_closures.contains(&id),
                p.fresh_closures.contains_key(&id),
                p.fn_wrappers.contains_key(&id),
                p.cpu_targets.contains_key(&id),
            ));
            out.push((name.to_string(), text));
        }
    }
    out
}

/// What a function keeps of the values it uses and what it lends ([`std_keeps`]).
#[derive(Default)]
pub struct Keeps {
    pub name: String,
    /// The values it keeps by a share or a copy of its own.
    pub kept: usize,
    /// Those it takes over from its callers and its closures' makers, which keep them then.
    pub taken: usize,
    /// The locals and loops marked as holding nothing (`LocalDef::cursor`, `ForOf::elems_stay`).
    pub lent: usize,
}

/// [`Keeps`] of each checked function of `p` in std (`VELT_STD_KEEPS`): where a body from std's unit
/// keeps less than the same body in a whole check, or lends more, the program may replace what it
/// uses. In a debug compiler only functions the program reaches.
pub fn std_keeps(p: &hir::Program) -> Vec<Keeps> {
    let names = Hashing::new(p);
    let mut out = Vec::new();
    for (i, d) in p.defs.iter().enumerate() {
        let id = DefId(i as u32);
        let (name, Def::Fn(f)) = (names.name(id), d) else {
            continue;
        };
        // Not what std's generators write for a program (`<generated>/std/...`): it is checked with the
        // program, and named by a number that another check gives another function.
        if !name.starts_with("std/") || p.unchecked.contains(&id) || p.glue_bodies.contains(&id) {
            continue;
        }
        // A body checked again for the program that nothing of it reaches: ownership leaves it.
        if (p.live.as_ref()).is_some_and(|live| !live.contains(&id)) {
            continue;
        }
        let mut keeps = Keeps {
            name: name.to_string(),
            kept: f.captures.iter().filter(|c| c.share).count(),
            taken: (f.params.iter().filter(|p| p.mode == hir::PassMode::Owned)).count(),
            lent: f.body.locals.iter().filter(|l| l.cursor).count(),
        };
        crate::visit_ref::block(&f.body.block, &mut keeps);
        // A place lent to a function that takes its parameter over: lowering gives it a reference of its
        // own (velt_vir `consume`), as it does where the body shares it.
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let (d, args, skip) = match &e.kind {
                hir::ExprKind::Call {
                    callee: hir::Callee::Def(d, _),
                    args,
                } => (*d, args, 0),
                hir::ExprKind::New { def, args, .. } => match p.defs.get(def.0 as usize) {
                    Some(Def::Adt(a)) if a.ctor.is_some() => (a.ctor.unwrap_or(*def), args, 1),
                    _ => return,
                },
                _ => return,
            };
            let Some(Def::Fn(g)) = p.defs.get(d.0 as usize) else {
                return;
            };
            let params = &g.params[g.captures.len()..];
            keeps.kept += (args.iter().zip(params.iter().skip(skip)))
                .filter(|(a, p)| p.mode == hir::PassMode::Owned && lent_place(a))
                .count();
        });
        out.push(keeps);
    }
    out
}

/// Is `e` a place read as a borrow?
fn lent_place(e: &hir::Expr) -> bool {
    use hir::{ExprKind as E, UseMode::Borrow};
    match &e.kind {
        E::Local(_, m) | E::Field { mode: m, .. } | E::Index { mode: m, .. } => *m == Borrow,
        E::UnwrapSome(_, m) | E::UnwrapVariant { mode: m, .. } => *m == Borrow,
        E::Upcast(x) | E::Downcast(x) | E::WrapSome(x) => lent_place(x),
        _ => false,
    }
}

impl crate::visit_ref::Visit for Keeps {
    fn stmt(&mut self, s: &hir::Stmt) {
        self.lent += usize::from(matches!(
            s.kind,
            hir::StmtKind::ForOf {
                elems_stay: true,
                ..
            }
        ));
    }

    fn expr(&mut self, e: &hir::Expr) {
        if let hir::ExprKind::Call { callee, .. } = &e.kind {
            use hir::{Callee::Intrinsic, Intrinsic as I};
            self.kept += usize::from(matches!(callee, Intrinsic(I::Share | I::Clone)));
        }
    }
}

/// `debug` with `DefId(n)` replaced by the definition's name, `TyId(n)` by its structural hash
/// and every `Span { … }` removed.
fn canonical(h: &mut Hashing<'_>, debug: &str) -> String {
    let mut out = String::with_capacity(debug.len());
    let mut tys: FxHashMap<u32, u64> = FxHashMap::default();
    let mut rest = debug;
    while let Some(at) = next_marker(rest) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.starts_with('"') {
            // A string (a literal's text, a name): copied as it is, so text in std that reads
            // like a marker (`"DefId(1)"`) stays text.
            let end = string_end(tail);
            out.push_str(&tail[..end]);
            rest = &tail[end..];
        } else if let Some(after) = tail.strip_prefix("Span {") {
            // `Span { file: FileId(1), lo: 2, hi: 3 }`: no braces inside.
            let end = after.find('}').map_or(after.len(), |e| e + 1);
            rest = &after[end..];
        } else if let Some((n, after)) = number_in(tail, "DefId(").filter(|(n, _)| in_defs(h, *n)) {
            out.push('@');
            out.push_str(h.name(DefId(n)));
            rest = after;
        } else if let Some((n, after)) =
            number_in(tail, "TyId(").filter(|(n, _)| (*n as usize) < h.p.types.len())
        {
            let hash = *tys.entry(n).or_insert_with(|| h.ty(TyId(n)));
            out.push_str(&format!("#{hash:x}"));
            rest = after;
        } else if let Some((n, after)) = index_in(tail, EXPORTED) {
            // An index into the program's C exports (`exportedAddress(f)`): the export it names.
            out.push_str(EXPORTED);
            match h.p.c_exports.get(n as usize) {
                Some(e) => out.push_str(&e.name),
                None => out.push_str(&n.to_string()),
            }
            rest = after;
        } else if let Some((n, after)) = index_in(tail, IMPL_INDEX) {
            // An index into the program's implementations, which differ between programs: the
            // implementation it names (interface, its arguments and the implementing type).
            out.push_str(IMPL_INDEX);
            match h.p.impls.get(n as usize) {
                Some(imp) => {
                    let args: Vec<u64> = imp.iface_args.iter().map(|t| h.ty(*t)).collect();
                    let iface = h.name(imp.iface);
                    out.push_str(&format!("{iface}{args:x?}@{:x}", h.ty(imp.ty)));
                }
                None => out.push_str(&n.to_string()),
            }
            rest = after;
        } else {
            // A marker's prefix without its number: keep one byte and go on.
            out.push_str(&tail[..1]);
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Is `n` a definition of the program (a number out of range is left as it is, not looked up)?
fn in_defs(h: &Hashing<'_>, n: u32) -> bool {
    (n as usize) < h.p.defs.len()
}

/// The length of the debug form of a string at the start of `s` (`"…"`, with `\"` and `\\`
/// escapes), its quotes included; all of `s` when it isn't closed.
fn string_end(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    s.len()
}

/// How `exportedAddress(f)`'s index into `Program::c_exports` shows in the debug form.
const EXPORTED: &str = "callee: Intrinsic(ExportedAddress), args: [Expr { kind: Lit(Int(";

/// How an implementation's index (`ExprKind::ToDyn`) shows in the debug form.
const IMPL_INDEX: &str = "impl_index: ";

/// The position of the next string, `Span {`, `DefId(`, `TyId(` or implementation index in `s`.
fn next_marker(s: &str) -> Option<usize> {
    ["\"", "Span {", "DefId(", "TyId(", IMPL_INDEX, EXPORTED]
        .iter()
        .filter_map(|m| s.find(m))
        .min()
}

/// `s` starting with `prefix`, a number and `)`: the number and what follows.
fn number_in<'s>(s: &'s str, prefix: &str) -> Option<(u32, &'s str)> {
    let after = s.strip_prefix(prefix)?;
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    let n = after[..digits].parse().ok()?;
    let close = after[digits..].strip_prefix(')')?;
    Some((n, close))
}

/// `s` starting with `prefix` and a number: the number and what follows.
fn index_in<'s>(s: &'s str, prefix: &str) -> Option<(u32, &'s str)> {
    let after = s.strip_prefix(prefix)?;
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    Some((after[..digits].parse().ok()?, &after[digits..]))
}

#[cfg(test)]
mod tests {
    use super::{index_in, next_marker, number_in, string_end};

    #[test]
    fn markers_and_numbers() {
        assert_eq!(next_marker("a TyId(3) DefId(1)"), Some(2));
        assert_eq!(next_marker("x \"DefId(1)\""), Some(2));
        assert_eq!(next_marker("nothing"), None);
        assert_eq!(number_in("DefId(42) rest", "DefId("), Some((42, " rest")));
        assert_eq!(number_in("DefId(x)", "DefId("), None);
        assert_eq!(index_in("impl_index: 7 }", "impl_index: "), Some((7, " }")));
        assert_eq!(string_end(r#""a\"DefId(1)" rest"#), 13);
        assert_eq!(string_end(r#""a\\" b""#), 5);
    }
}
