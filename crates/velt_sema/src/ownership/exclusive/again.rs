//! `check_exclusive` of a kept check's reload (`crate::kept_checks`): asked again only of the functions
//! that reach one the edit made another (`REACH` there), with those that asked about function values
//! they don't name.
//!
//! What a function's check goes by is its own body, and what is known of those it names ([`Tables`]):
//! where neither it nor any function below it is another, both are the kept check's, and so is its
//! outcome. What looks further than that is made again over the program and compared: what code not
//! known where it runs may replace or write.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use super::fn_values::FnValues;
use super::reentrant_kept::{captures_again, Walks};
use super::{captures_two, check_fns, let_borrow, overlap, runs_code, stores, Tables};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef};
use crate::units::codec::content_of;

thread_local! {
    /// What this thread's last check asked again beside the functions that reach an edited one.
    static ASKED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What this thread's last check asked again beside the functions that reach an edited one, once; `None`: it
/// didn't go by the kept answers.
pub(crate) fn left() -> Option<String> {
    ASKED.take()
}

/// The kept check's answers, and what it made of the bodies.
pub(crate) struct Kept {
    tables: Tables,
    walks: Walks,
    two: bool,
    /// The functions whose check asked about function values or hooks they don't name: asked again
    /// each time.
    pub around: Vec<DefId>,
    runs_code: FxHashSet<DefId>,
    reaches_writes: FxHashSet<DefId>,
    /// The functions it changed, with what they held before and as it left them.
    changed: FxHashMap<DefId, (u64, Def)>,
}

impl Kept {
    /// Runs the check over the whole program and keeps what it found; `None` where it reports
    /// anything.
    pub(crate) fn of(cx: &mut Ctx) -> Option<Kept> {
        let reported = cx.diags.len();
        let fns: Vec<DefId> = cx.unit_fns();
        let before: Vec<u64> = (fns.iter())
            .map(|d| content_of(&cx.defs[d.0 as usize]))
            .collect();
        velt_common::give_up::point();
        let mut walks = Walks::default();
        let tables = Tables::of(cx, &fns, Some(&mut walks));
        let two = captures_two(cx, &fns);
        let around = check_fns(cx, &fns, &tables, two);
        if cx.diags.len() != reported {
            return None;
        }
        velt_common::give_up::point();
        let changed = (fns.iter().zip(before))
            .filter(|(d, was)| content_of(&cx.defs[d.0 as usize]) != *was)
            .filter_map(|(d, was)| Some((*d, (was, cx.defs[d.0 as usize].clone()?))))
            .collect();
        Some(Kept {
            tables,
            walks,
            two,
            around,
            runs_code: cx.runs_code.clone(),
            reaches_writes: cx.reaches_writes.clone(),
            changed,
        })
    }

    /// The check of a reload in which the functions `other` alone are not as in the kept check, and
    /// `reach`, in the order of `Ctx::unit_fns` and with the closures of each, are those that reach
    /// them or look around. `Err`, and `cx` as it was: over the whole program, and why.
    pub(crate) fn again(
        &self,
        cx: &mut Ctx,
        other: &[DefId],
        reach: &[DefId],
    ) -> Result<(), &'static str> {
        let reported = cx.diags.len();
        let were: Vec<(DefId, Option<Def>)> = (reach.iter())
            .map(|d| (*d, cx.defs[d.0 as usize].clone()))
            .collect();
        // With what an edit left of a closure it took out: no function of the program any more, but a
        // definition that is other, asked what it replaces and runs (nothing).
        let mut all: FxHashSet<DefId> = reach.iter().copied().collect();
        let left = |d: &&DefId| matches!(cx.defs[d.0 as usize], Some(Def::Fn(_)));
        all.extend(other.iter().filter(left));
        let mut done = self.checked(cx, other, reach, &all);
        if done.is_ok() && cx.diags.len() != reported {
            done = Err("something is reported");
        }
        if done.is_err() {
            cx.diags.truncate(reported);
            for (d, def) in were {
                cx.defs[d.0 as usize] = def;
            }
            return done;
        }
        for (d, (_, def)) in self.changed.iter().filter(|(d, _)| !all.contains(d)) {
            cx.defs[d.0 as usize] = Some(def.clone());
        }
        Ok(())
    }

    /// `all`: `reach`, and what is left of the closures an edit took out.
    fn checked(
        &self,
        cx: &mut Ctx,
        other: &[DefId],
        reach: &[DefId],
        all: &FxHashSet<DefId>,
    ) -> Result<(), &'static str> {
        // A body it changed is put back only over the one it was made of: one that isn't in reach is no
        // other, so it is as it was when the kept check came here.
        debug_assert!(
            (self.changed.iter().filter(|(d, _)| !all.contains(d)))
                .all(|(d, (was, _))| content_of(&cx.defs[d.0 as usize]) == *was),
            "ICE: a body `check_exclusive` changes is other, and not in reach"
        );
        cx.hooked_classes = runs_code::hooked_classes(cx);
        let mut in_order: Vec<DefId> = all.iter().copied().collect();
        in_order.sort_unstable();
        let same = stores::say_the_same(cx, &self.tables.stores, other) && {
            let bodies: Vec<(DefId, &FnDef)> = (in_order.iter())
                .filter_map(|d| match &cx.defs[d.0 as usize] {
                    Some(Def::Fn(f)) => Some((*d, f)),
                    _ => None,
                })
                .collect();
            let calls = let_borrow::Checking(cx);
            self.tables.value_params.say_the_same(&bodies, &calls)
        };
        let made;
        let (tables, how) = match same {
            true => {
                cx.runs_code = self.runs_code.clone();
                cx.reaches_writes = self.reaches_writes.clone();
                (&self.tables, "kept")
            }
            false => {
                let ran = (&self.runs_code, &self.reaches_writes);
                let (found, how) = match self.tables.again(cx, ran, &in_order, other) {
                    Some(found) => (found, "by those that reach it"),
                    None => (Tables::found(cx), "over the program"),
                };
                made = found;
                (&made, how)
            }
        };
        if crate::kept_rules::checks() {
            // The kept ones are compared with what the edited program says below.
            let found = tables.differs(cx, how != "kept");
            if let Some(what) = found {
                panic!("ICE: the kept tables of check_exclusive ({how}) are other than a whole check's: {what}");
            }
        }
        let was = (&self.tables.again, &self.walks);
        let (captures, closures) = captures_again(cx, was, &tables.stores, (other, all))?;
        captures.put(cx);
        let as_before = match how {
            "kept" => {
                let others = other.iter().chain(&in_order).copied();
                let values = self.tables.values.again(cx, others);
                let replaced = overlap::Replaced::of(cx, &tables.stores, &values);
                let written = runs_code::borrowed_code_written(cx);
                if crate::kept_rules::checks() {
                    let whole = overlap::Replaced::of(cx, &tables.stores, &FnValues::of(cx));
                    assert!(
                        replaced == whole,
                        "ICE: what the function values of an edited program write is other than a whole check's"
                    );
                }
                replaced == self.tables.replaced && written == self.tables.written
            }
            _ => tables.replaced == self.tables.replaced && tables.written == self.tables.written,
        };
        if !as_before {
            return Err("other places that code not known where it runs may write");
        }
        ASKED.set(Some(format!("{how}, closures: {closures}")));
        let two = self.two || captures_two(cx, reach);
        check_fns(cx, reach, tables, two);
        Ok(())
    }
}
