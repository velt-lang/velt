//! Why a check with error-set variables (`throws::vars`) is made again without them, printed with
//! `VELT_SEMA_TIMINGS`: each round after it carries a set one step further only, so a large program
//! may take many. What was assumed of a variable that didn't hold, or what variables can't say, with
//! the place in the program and the one in the checker; and for each round after it, the types whose
//! errors grew. Off, a note costs one thread-local read.

use std::cell::RefCell;
use std::panic::Location;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::TyId;

/// How many reasons are printed.
const MOST: usize = 12;

#[derive(Default)]
struct Notes {
    /// Each variable that was taken to have some set, and where.
    assumed: Vec<(u32, At)>,
    /// Each variable whose set must be some type exactly, and where that was found.
    exact: Vec<(u32, At)>,
    /// What gave the variables up, whatever their sets are.
    cant: Vec<At>,
}

/// A place in the program, and the one in the checker.
type At = (String, &'static Location<'static>);

thread_local! {
    static NOTES: RefCell<Notes> = RefCell::new(Notes::default());
}

impl Ctx<'_> {
    /// The function being checked, and where it is.
    fn place_checked(&self) -> String {
        let Some(f) = self.checking.last().and_then(|&d| self.try_fn(d)) else {
            return "no function".into();
        };
        let path = self.modules.get(f.module).map_or("", |m| m.path.as_str());
        format!("{path} byte {} (`{}`)", f.span.lo, f.name)
    }

    /// Variable `v` is taken to have the set `set` from here on ([`Ctx::assumptions_hold`]).
    #[track_caller]
    pub(super) fn assume_var(&mut self, v: u32, set: TyId) {
        self.fn_sites.var_sets.assumed.push((v, set));
        if crate::timings::on() {
            let at = (self.place_checked(), Location::caller());
            NOTES.with(|n| n.borrow_mut().assumed.push((v, at)));
        }
    }

    /// The variables can't say what was met here: the program is checked again with their solved sets.
    #[track_caller]
    pub(crate) fn vars_cant_say(&mut self) {
        self.fn_sites.var_sets.unsupported = true;
        if crate::timings::on() {
            let at = (self.place_checked(), Location::caller());
            NOTES.with(|n| n.borrow_mut().cant.push(at));
        }
    }

    /// The variable `v`'s set must be one type exactly, or the variables are given up.
    #[track_caller]
    pub(super) fn note_exact(&self, v: u32) {
        if crate::timings::on() {
            let at = (self.place_checked(), Location::caller());
            NOTES.with(|n| n.borrow_mut().exact.push((v, at)));
        }
    }

    /// Prints what the round that ends here gave its variables up for: `failed`, the variables whose set
    /// is not the one assumed, and `inexact`, those whose set is not the one type it had to be.
    pub(super) fn say_given_up(&self, failed: &[u32], inexact: &[u32]) {
        if !crate::timings::on() {
            return;
        }
        let notes = NOTES.take();
        let of = |list: &'_ [(u32, At)], vars: &[u32]| -> Vec<At> {
            let found = list.iter().filter(|n| vars.contains(&n.0));
            found.map(|n| n.1.clone()).collect()
        };
        let (wrong, other) = (of(&notes.assumed, failed), of(&notes.exact, inexact));
        let all = (notes.cant.iter().map(|n| ("can't say", n)))
            .chain(wrong.iter().map(|n| ("assumed too little", n)))
            .chain(other.iter().map(|n| ("not the one type", n)));
        let mut by: Vec<(&str, &At, usize)> = vec![];
        for (what, n) in all {
            match by.iter_mut().find(|b| b.0 == what && b.1 .1 == n.1) {
                Some(b) => b.2 += 1,
                None => by.push((what, n, 1)),
            }
        }
        by.sort_by_key(|b| std::cmp::Reverse(b.2));
        for (what, (place, at), times) in by.into_iter().take(MOST) {
            let (file, line) = (at.file(), at.line());
            eprintln!(
                "velt-sema: variables given up: {what} at {file}:{line}, {times} times, first in {place}"
            );
        }
        let rejects = self.fn_sites.reject_values;
        if rejects > 0 {
            eprintln!("velt-sema: variables given up: `reject` used as a value, {rejects} times");
        }
        if self.fn_sites.sites_grew {
            eprintln!(
                "velt-sema: variables given up: a function type got errors beside its variable"
            );
        }
    }

    /// Prints the function types whose errors this round added to, and where a value that brought them
    /// was stored: what the round after it is for.
    pub(super) fn say_grown(&self) {
        if !crate::timings::on() || !self.fn_sites.again() {
            return;
        }
        let (before, now) = (&self.fn_sites.seeds, &self.fn_sites.found);
        let place = |s: Span| {
            let m = self.modules.iter().find(|m| m.file == s.file);
            format!("{} byte {}", m.map_or("?", |m| m.path.as_str()), s.lo)
        };
        let mut grown: Vec<Span> = (now.sites.iter())
            .filter(|(s, set)| before.sites.get(s).map_or(0, Vec::len) < set.len())
            .map(|(s, _)| *s)
            .collect();
        grown.sort_by_key(|s| (s.file, s.lo));
        if !grown.is_empty() {
            eprintln!(
                "velt-sema: errors grew at {} function or promise types",
                grown.len()
            );
        }
        for &s in grown.iter().take(MOST) {
            let from = match now.origins.last_store(s) {
                Some(at) => format!(", by what is stored at {}", place(at)),
                None => String::new(),
            };
            eprintln!("velt-sema:   the one at {}{from}", place(s));
        }
    }
}

/// A round starts: nothing is noted yet.
pub(super) fn forget() {
    if crate::timings::on() {
        NOTES.take();
    }
}
