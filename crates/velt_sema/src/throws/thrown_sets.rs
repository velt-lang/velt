//! What a check found the program to throw, in a form that doesn't depend on the order it was found
//! in, for the test that the order of the bodies changes nothing
//! (crates/veltc/tests/eager_std_identity/body_order.rs, #7066):
//!
//! - `VELT_CHECK_BODIES=reverse` or `random:<seed>` changes the order (`crate::body_order`);
//! - `VELT_THROWN_SETS=<file>` appends what this module says of the program's own code, after a
//!   `# <root module>` line: what each function throws and gives back, and what each function type
//!   and promise type written without errors holds.

use std::fmt::Write as _;
use std::io::Write as _;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

/// Appends the sets of the finished check `cx` to the file `VELT_THROWN_SETS` names, if it is set.
pub(crate) fn write(cx: &mut Ctx) {
    // A generator host inherits the environment. Its build must never contribute
    // types to the outer check. Keep only the final check after a loader retry.
    let report = crate::body_order::report_path("types")
        .filter(|_| cx.lazy.check_only && cx.units_stage != crate::units::Stage::Std);
    let append = report.is_none();
    let Some(path) = report.or_else(|| std::env::var_os("VELT_THROWN_SETS").map(Into::into)) else {
        return;
    };
    let mut lines = functions(cx, !append);
    lines.extend(sites(cx));
    lines.sort();
    lines.dedup();
    let mut text = format!("# {}\n", cx.modules[cx.root].path);
    for l in lines {
        let _ = writeln!(text, "{l}");
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(&path);
    if let Err(e) = file.and_then(|mut f| f.write_all(text.as_bytes())) {
        let path = path.to_string_lossy();
        eprintln!("velt: VELT_THROWN_SETS: cannot write {path}: {e}");
    }
}

/// What each function throws and gives back. A closure is named by its
/// place alone, as its number is the order's; the adapters a check makes at their first use
/// (`Ctx adapter.update`, `<any as (f64) => f64>`) are no code of the program.
fn functions(cx: &mut Ctx, include_std: bool) -> Vec<String> {
    let mut out = vec![];
    for i in 0..cx.info.len() {
        let d = DefId(i as u32);
        // Not one a check gave up again (a closure of a trial).
        let (DefInfo::Fn(f), Some(_)) = (&cx.info[i], &cx.defs[i]) else {
            continue;
        };
        let (at, name, ret) = (f.span, f.name.clone(), f.ret);
        let Some(place) = place(cx, at, include_std) else {
            continue;
        };
        if name.contains(" adapter.") || name.starts_with('<') {
            continue;
        }
        let name = match name.contains("{closure#") {
            true => "closure",
            false => name.as_str(),
        };
        let mut params = String::new();
        let _ = write!(
            params,
            " changed={:x}/{:x} written={:x}/{:x} known={:x}/{:x}",
            f.modified_params,
            f.modified_captures,
            f.written_params,
            f.written_captures,
            f.known_params,
            f.known_captures
        );
        if let Some(crate::hir::Def::Fn(def)) = &cx.defs[i] {
            for p in &def.params {
                let mutable = def
                    .body
                    .locals
                    .get(p.local.0 as usize)
                    .is_some_and(|l| l.mutable);
                let _ = write!(
                    params,
                    " {:?} {} mutable={mutable}",
                    p.mode,
                    cx.display(p.ty)
                );
            }
            for c in &def.captures {
                let _ = write!(
                    params,
                    " capture {:?} share={} counted={}",
                    c.mode, c.share, c.counted
                );
            }
        }
        let thrown = cx.fn_throws(d);
        let (ret, thrown) = (cx.solved_type(ret), set(cx, thrown));
        out.push(format!(
            "fn {place} {name}({params}): {} throws {thrown}",
            cx.display(ret)
        ));
    }
    out
}

/// What each function type and promise type without written errors holds.
fn sites(cx: &mut Ctx) -> Vec<String> {
    let mut out = vec![];
    for (at, t) in cx.fn_sites.sites.clone() {
        let Some(place) = place(cx, at, false) else {
            continue;
        };
        let t = cx.solved_type(t);
        let held = match *cx.ty.kind(t) {
            TyKind::FnPtr { throws, .. } => throws,
            TyKind::Promise(_, e) => e,
            _ => continue,
        };
        out.push(format!("type {place}: {}", set(cx, Some(held))));
    }
    out
}

/// The members of an error type, by how they read.
fn set(cx: &mut Ctx, t: Option<TyId>) -> String {
    let Some(t) = t else {
        return "never".into();
    };
    let t = cx.solved_type(t);
    let mut members: Vec<String> = (cx.error_members(t).into_iter())
        .map(|m| cx.display(m))
        .collect();
    members.sort();
    match members.is_empty() {
        true => "never".into(),
        false => members.join(" | "),
    }
}

/// The test of body schedules compares the checked functions of std too.
fn place(cx: &Ctx, at: Span, include_std: bool) -> Option<String> {
    let m = cx
        .modules
        .iter()
        .find(|m| m.file == at.file && (include_std || !m.is_std))?;
    Some(format!("{}:{}", m.path, at.lo))
}
