//! Recursion in functions whose return types are inferred, with TypeScript's rule: only a use
//! of the function inside its own `return` expressions (directly, or through other functions
//! whose return expressions use it) needs a return type annotation.
//!
//! A use of a function whose body is being checked (`ensure_body`) cannot know the function's
//! type yet: it gets the error type (a placeholder, which silences the errors that follow from
//! it) and is recorded. When the body is done, its return type is inferred from its `return`s.
//! If that type contains the error type, the returns depended on the function itself: that is
//! reported, and the body stays as checked. Otherwise the type is known: the work done since
//! the body started (diagnostics, IDE records, the bodies checked meanwhile) is rolled back and
//! the body is checked again against the known type. So a function body is checked at most
//! twice for each recursive function being inferred around it (normally once), and only
//! programs with such recursion pay for the second pass.

use rustc_hash::FxHashMap;

use velt_common::{Diagnostic, Span};

use super::recheck::Mark;
use crate::ctx::Ctx;
use crate::defs::{FnKind, FnSource};
use crate::hir::DefId;
use crate::written_types::written_param;

#[derive(Clone, Default)]
pub(crate) struct RecState {
    /// Functions used before their inferred return type was known, by function.
    pending: FxHashMap<DefId, Pending>,
    /// Functions whose self-referring return type was reported.
    pub(super) reported: Vec<DefId>,
    /// Checking a `return` expression of a body whose return type is inferred.
    pub in_return: bool,
    /// How many bodies and module constants (and `let`s) were checked so far.
    pub(super) done: usize,
    /// The key orders of types reduced during the check that runs (`Ctx::note_parts_order`), which
    /// stay whatever of it is undone. In `Ctx::key_orders` once the outermost is done.
    pub(crate) type_orders: Vec<(DefId, Vec<u32>)>,
    /// Where those are in `Ctx::key_orders`: a try outside every body (of a field's initializer)
    /// that is undone cuts that list too, and they stay.
    pub(crate) type_orders_at: Vec<usize>,
    /// How many checks kept their notes apart so far (`recheck::Frame::id`).
    pub(super) frames: u32,
    /// How many tries are being checked whose bodies are kept (`Mark::rollback_keeping_bodies`).
    pub keeping_tries: u32,
    /// How many trials of constants that are done again the outermost has held (`driver::self_typed`).
    pub(super) typing_tries: usize,
    /// The constants such a trial knows in part.
    pub(super) typing_in_part: Vec<DefId>,
    /// The defaults whose check was undone (`once_done.rs`).
    pub(super) once_left: Vec<super::recheck::once_done::OnceDone>,
    /// The functions of undone checks, left without a body (`recheck::drop_orphan`): no live code
    /// may name one.
    pub(crate) orphans: rustc_hash::FxHashSet<DefId>,
    /// The definitions literals of bodies checked again are made in (`made_again.rs`).
    pub(super) again: super::made_again::MadeAgain,
    /// The closures those bodies made, for their checks to make again (`recheck::reuse_closure`).
    pub(super) offered: Vec<DefId>,
    /// Where their additions stood (`recheck_places.rs`).
    pub(super) places: super::recheck::ListPlaces,
}

/// The first use of a function before its return type is known (preferring one in a `return`
/// expression): where, and the bodies being checked from the function to the use.
#[derive(Clone)]
pub(crate) struct Pending {
    at: Span,
    in_return: bool,
    chain: Vec<DefId>,
}

/// `d`'s return type is needed at `at` while its body, which decides it, is being checked.
pub(crate) fn placeholder(cx: &mut Ctx, d: DefId, at: Span) {
    let start = cx.checking.iter().position(|x| *x == d).unwrap_or(0);
    super::recheck::read_open(cx, start);
    let p = Pending {
        at,
        in_return: cx.rec.in_return,
        chain: cx.checking[start..].to_vec(),
    };
    let e = cx.rec.pending.entry(d).or_insert_with(|| p.clone());
    if p.in_return && !e.in_return {
        *e = p;
    }
}

/// After the first check of `d`'s body: whether it must be checked again (its return type,
/// now known, was needed before; everything since `mark` has been rolled back).
pub(crate) fn needs_second_pass(cx: &mut Ctx, d: DefId, mark: &Mark) -> bool {
    let Some(p) = cx.rec.pending.remove(&d) else {
        return false;
    };
    if cx.ty.has_error(cx.fn_info(d).ret) {
        report_cycle(cx, d, &p);
        return false;
    }
    // A function being inferred around this one also waits: its second pass checks this
    // body again anyway.
    let outer_waits = cx
        .checking
        .iter()
        .any(|o| *o != d && cx.rec.pending.contains_key(o));
    if outer_waits {
        return false;
    }
    mark.rollback(cx);
    true
}

/// `d`'s return type depends on itself (`p`: where it is used).
fn report_cycle(cx: &mut Ctx, d: DefId, p: &Pending) {
    if cx.rec.reported.contains(&d) {
        return;
    }
    cx.rec.reported.push(d);
    cx.made.reported.push(d);
    let mut chain: Vec<String> = p
        .chain
        .iter()
        .map(|x| format!("`{}`", short_name(cx, *x)))
        .collect();
    let f = cx.fn_info(d);
    let name = short_name(cx, d);
    let what = if f.kind == FnKind::Free {
        "function"
    } else {
        "method"
    };
    let from = match f.is_generator {
        true => "`yield`s",
        false => "`return` expressions",
    };
    let why = if chain.len() <= 1 {
        format!("its return type is inferred from its {from}, which use `{name}` itself")
    } else {
        chain.push(format!("`{name}`"));
        format!(
            "its return type is inferred from its {from}, which use it again: {}",
            chain.join(" → ")
        )
    };
    let fix = format!("write the return type: `{}`", annotated_signature(cx, d));
    let span = f.name_span;
    cx.error(
        Diagnostic::error(
            format!("{what} `{name}` needs a return type annotation"),
            span,
        )
        .with_label(p.at, "used here before its return type is known")
        .with_note(why)
        .with_note(fix),
    );
}

/// `d`'s declaration with a placeholder return type, as the user writes it: a function, a
/// generic arrow constant or a method, with its own type parameters and its parameters.
fn annotated_signature(cx: &Ctx, d: DefId) -> String {
    let f = cx.fn_info(d);
    let names = &f.generics.names;
    let owner = f
        .owner
        .and_then(|o| cx.adt(o))
        .map_or(0, |a| a.generics.len());
    let own = &names[owner.min(names.len())..];
    let generics = if own.is_empty() {
        String::new()
    } else {
        format!("<{}>", own.join(", "))
    };
    // As written where the declaration is at hand (`n: number`, not the resolved `f64`).
    let written = match f.source.get() {
        Some(FnSource::Decl(decl)) => Some(&decl.sig),
        Some(FnSource::Default(sig, _)) => Some(sig),
        None => None,
    }
    .filter(|sig| sig.params.len() == f.params.len());
    let params: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| match written {
            Some(sig) => {
                let wp = &sig.params[i];
                let q = if wp.optional { "?" } else { "" };
                let rest = if wp.rest { "..." } else { "" };
                format!("{rest}{}{q}: {}", p.name, written_param(wp))
            }
            None => format!("{}: {}", p.name, cx.display_in(p.ty, names)),
        })
        .collect();
    let params = params.join(", ");
    let name = short_name(cx, d);
    let simple = name.rsplit('.').next().unwrap_or(&name);
    if cx.generic_arrow_all.contains(&f.name_span) {
        format!("const {simple} = {generics}({params}): … =>")
    } else if f.kind == FnKind::Free {
        format!("function {simple}{generics}({params}): …")
    } else {
        format!("{simple}{generics}({params}): …")
    }
}

/// Function `d`'s name without its module path (`Countdown.count`).
pub(crate) fn short_name(cx: &Ctx, d: DefId) -> String {
    let name = &cx.fn_info(d).name;
    name.rsplit("::").next().unwrap_or(name).to_string()
}

#[cfg(test)]
impl crate::units::codec::unit::Fresh for RecState {
    fn shape(&self) -> String {
        let (p, r, done) = (self.pending.len(), self.reported.len(), self.done);
        format!(
            "{p} pending, {r} reported, {} returning, {done} done",
            self.in_return
        )
    }
}
