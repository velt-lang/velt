//! `check_exclusive` of a kept check's reload (`crate::kept_checks`): asked again only of the functions
//! that reach one the edit made another (`REACH` there), with those that asked about function values
//! they don't name.
//!
//! What a function's check goes by is its own body, and what is known of those it names ([`Tables`]):
//! where neither it nor any function below it is another, both are the kept check's, and so is its
//! outcome. What looks further than that is made again over the program and compared: what code not
//! known where it runs may replace or write.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{captures_two, check_fns, let_borrow, overlap, reentrant, runs_code, stores, Tables};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef};
use crate::units::codec::content_of;

/// The kept check's answers, and what it made of the bodies.
pub(crate) struct Kept {
    tables: Tables,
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
        let tables = Tables::of(cx, &fns);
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
        let mut done = self.checked(cx, other, reach);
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
        let reach: FxHashSet<DefId> = reach.iter().copied().collect();
        // (One of `other` that isn't in reach is a closure that is gone.)
        let stays = |d: &DefId| !reach.contains(d) && other.binary_search(d).is_err();
        for (d, (_, def)) in self.changed.iter().filter(|(d, _)| stays(d)) {
            cx.defs[d.0 as usize] = Some(def.clone());
        }
        Ok(())
    }

    /// The check of the functions `all` alone, each with its closures, where no other knows more or less of them:
    /// the passes before left them so in `cx`, in which all others are finished. `Err`: another check's work.
    pub(crate) fn alone(&self, cx: &mut Ctx, all: &[DefId]) -> Result<(), &'static str> {
        let fns: Vec<DefId> = cx.unit_fns();
        let Some(stores) = stores::tell_others_the_same(cx, &self.tables.stores, all) else {
            return Err("what a call of it may replace");
        };
        let made = stores.map(|stores| self.tables.with(stores));
        let tables = made.as_ref().unwrap_or(&self.tables);
        let bodies: Vec<(DefId, &FnDef)> = (fns.iter())
            .filter_map(|d| match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => Some((*d, f)),
                _ => None,
            })
            .collect();
        let calls = let_borrow::Checking(cx);
        if !self.tables.value_params.tell_the_same(&bodies, &calls) {
            return Err("which of its parameters reach a function value");
        }
        if fns.iter().any(|d| self.around.contains(d)) {
            return Err("it runs a function it doesn't name");
        }
        let only: FxHashSet<DefId> = fns.iter().copied().collect();
        let again = reentrant::captures(cx, &tables.stores, &fns);
        again.of_only(&only).put(cx);
        let two = self.two || captures_two(cx, &fns);
        check_fns(cx, &fns, tables, two);
        Ok(())
    }

    fn checked(&self, cx: &mut Ctx, other: &[DefId], reach: &[DefId]) -> Result<(), &'static str> {
        let fns: Vec<DefId> = cx.unit_fns();
        let is_reached: FxHashSet<DefId> = reach.iter().copied().collect();
        // A body it changed is put back only over the one it was made of: one that isn't in reach is no
        // other, so it is as it was when the kept check came here, or a closure that is gone.
        debug_assert!(
            (self.changed.iter().filter(|(d, _)| !is_reached.contains(d))).all(|(d, (was, _))| {
                content_of(&cx.defs[d.0 as usize]) == *was
                    || other.binary_search(d).is_ok() && !fns.contains(d)
            }),
            "ICE: a body `check_exclusive` changes is other, and not in reach"
        );
        cx.hooked_classes = runs_code::hooked_classes(cx);
        let same = stores::say_the_same(cx, &self.tables.stores, other) && {
            let bodies: Vec<(DefId, &FnDef)> = (reach.iter())
                .filter_map(|d| match &cx.defs[d.0 as usize] {
                    Some(Def::Fn(f)) => Some((*d, f)),
                    _ => None,
                })
                .collect();
            let calls = let_borrow::Checking(cx);
            self.tables.value_params.say_the_same(&bodies, &calls)
        };
        let made;
        let tables = match same {
            true => {
                cx.runs_code = self.runs_code.clone();
                cx.reaches_writes = self.reaches_writes.clone();
                &self.tables
            }
            false => {
                made = Tables::found(cx);
                &made
            }
        };
        let again = reentrant::captures(cx, &tables.stores, &fns);
        if !again.same_but_for(&self.tables.again, &is_reached) {
            return Err("other captures a closure changes while it runs");
        }
        again.of_only(&is_reached).put(cx);
        if overlap::Replaced::of(cx, &tables.stores) != self.tables.replaced
            || runs_code::borrowed_code_written(cx) != self.tables.written
        {
            return Err("other places that code not known where it runs may write");
        }
        let two = self.two || captures_two(cx, reach);
        check_fns(cx, reach, tables, two);
        Ok(())
    }
}
