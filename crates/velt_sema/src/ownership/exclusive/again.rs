//! `check_exclusive` of a kept check's reload (`crate::kept_checks`): asked again only of the functions
//! that reach one the edit made another (`REACH` there), with those that asked about function values
//! they don't name.
//!
//! What a function's check goes by is its own body, and what is known of those it names ([`Tables`]):
//! where neither it nor any function below it is another, both are the kept check's, and so is its
//! outcome.
//!
//! What a function's answers in the tables are made of is its body and the answers of those it calls. So
//! they are made again for those that reach an edit alone, by the answers of all others, which reach
//! none of them ([`Kept::solved`]). What is one answer for the whole program (what code not known where
//! it runs may replace or write) is what each function adds to it: where those add what they did, it is
//! what it was.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use super::overlap::{Adds, Replaced};
use super::runs_code::Added;
use super::stores::Stores;
use super::{captures_two, check_fns, let_borrow, overlap, reentrant, runs_code, stores, Tables};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef};
use crate::kept_rules::checks;
use crate::units::codec::content_of;

/// What a table said of some functions: `None` where it had none.
pub(crate) type Were<V> = Vec<(DefId, Option<V>)>;

/// Takes what `map` says of the functions `of` out of it.
pub(crate) fn taken<V>(map: &mut FxHashMap<DefId, V>, of: &FxHashSet<DefId>) -> Were<V> {
    of.iter().map(|d| (*d, map.remove(d))).collect()
}

/// Makes `map` say what it did of those `were` is of.
pub(crate) fn put_back<V>(map: &mut FxHashMap<DefId, V>, were: Were<V>) {
    for (d, was) in were {
        match was {
            Some(was) => map.insert(d, was),
            None => map.remove(&d),
        };
    }
}

/// What a function adds to the answers that are one for the whole program.
type Adding = (Option<Adds>, Option<Added>);

fn adding(cx: &Ctx, stores: &Stores, d: DefId) -> Adding {
    (
        Replaced::added(cx, stores, d),
        runs_code::adds_written(cx, d),
    )
}

/// The kept check's answers, and what it made of the bodies.
pub(crate) struct Kept {
    /// Those of functions that reach an edit are taken out for a reload, and put back after it.
    tables: RefCell<Tables>,
    /// What each function adds, of those that do.
    adding: FxHashMap<DefId, Adding>,
    hooked_classes: FxHashSet<DefId>,
    two: bool,
    /// The functions whose check asked about function values or hooks they don't name: asked again
    /// each time.
    pub around: Vec<DefId>,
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
        let tables = Tables::of(cx, &fns);
        let two = captures_two(cx, &fns);
        let adding = (tables.stores.runs.keys())
            .map(|d| (*d, adding(cx, &tables.stores, *d)))
            .filter(|(_, adds)| *adds != (None, None))
            .collect();
        let around = check_fns(cx, &fns, &tables, two);
        if cx.diags.len() != reported {
            return None;
        }
        let changed = (fns.iter().zip(before))
            .filter(|(d, was)| content_of(&cx.defs[d.0 as usize]) != *was)
            .filter_map(|(d, was)| Some((*d, (was, cx.defs[d.0 as usize].clone()?))))
            .collect();
        Some(Kept {
            tables: RefCell::new(tables),
            adding,
            hooked_classes: cx.hooked_classes.clone(),
            two,
            around,
            changed,
        })
    }

    /// The check of a reload in which the functions `other` alone are not as in the kept check, `above`
    /// are they and those that reach them, and `reach` those and the ones that look around; both in the
    /// order of `Ctx::unit_fns` and with the closures of each. `Err`, and `cx` as it was: over the whole
    /// program, and why.
    pub(crate) fn again(
        &self,
        cx: &mut Ctx,
        other: &[DefId],
        (above, reach): (&[DefId], &[DefId]),
    ) -> Result<(), &'static str> {
        let reported = cx.diags.len();
        let were: Vec<(DefId, Option<Def>)> = (reach.iter())
            .map(|d| (*d, cx.defs[d.0 as usize].clone()))
            .collect();
        cx.hooked_classes = self.hooked_classes.clone();
        let mut tables = self.tables.borrow_mut();
        // A closure no body makes any more is other, above nothing, and still a definition: the whole
        // check counts it with the program's.
        let gone: FxHashSet<DefId> = other.iter().chain(above).copied().collect();
        let mut again: Vec<DefId> = gone.iter().copied().collect();
        again.sort_unstable();
        let was = crate::timings::pass("kept: tables again", || {
            solved(cx, &mut tables, &again, &gone)
        });
        let mut done = match was {
            Ok((stores, value_params)) => {
                let done = self.checked(cx, (&tables, None), reach, &gone);
                tables.stores.put_back(stores);
                tables.value_params.put_back(value_params);
                done
            }
            Err(why) => {
                crate::timings::say(|| format!("kept: tables over the whole program: {why}"));
                let made = Tables::found(cx);
                self.checked(cx, (&tables, Some(&made)), reach, &gone)
            }
        };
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
        for (d, (_, def)) in self.changed.iter().filter(|(d, _)| !reach.contains(d)) {
            cx.defs[d.0 as usize] = Some(def.clone());
        }
        Ok(())
    }

    fn checked(
        &self,
        cx: &mut Ctx,
        (kept, made): (&Tables, Option<&Tables>),
        reach: &[DefId],
        gone: &FxHashSet<DefId>,
    ) -> Result<(), &'static str> {
        let tables = made.unwrap_or(kept);
        let fns: Vec<DefId> = cx.unit_fns();
        let is_reached: FxHashSet<DefId> = reach.iter().copied().collect();
        // A body it changed is put back only over the one it was made of: one that isn't in reach is no
        // other, so it is as it was when the kept check came here.
        assert!(
            !checks()
                || (self.changed.iter().filter(|(d, _)| !is_reached.contains(d)))
                    .all(|(d, (was, _))| content_of(&cx.defs[d.0 as usize]) == *was),
            "ICE: a body `check_exclusive` changes is other, and not in reach"
        );
        let again = crate::timings::pass("kept: captures again", || {
            reentrant::captures(cx, &tables.stores, &fns)
        });
        if !again.same_but_for(&kept.again, &is_reached) {
            return Err("other captures a closure changes while it runs");
        }
        again.of_only(&is_reached).put(cx);
        let none: Adding = (None, None);
        let adds_the_same =
            |d: &DefId| adding(cx, &tables.stores, *d) == *self.adding.get(d).unwrap_or(&none);
        if (made.is_some() || !gone.iter().all(adds_the_same))
            && (overlap::Replaced::of(cx, &tables.stores) != kept.replaced
                || runs_code::borrowed_code_written(cx) != kept.written)
        {
            return Err("other places that code not known where it runs may write");
        }
        if checks() {
            compare(cx, tables);
        }
        let two = self.two || captures_two(cx, reach);
        crate::timings::pass("kept: exclusive asked again", || {
            check_fns(cx, reach, tables, two);
        });
        Ok(())
    }
}

/// Makes `tables` those of the program as it is now: the answers of the functions `above` (`gone` as a
/// set), by those of all others. What they said of them before.
/// `Err`, and `tables` as they were: they have to be made over the whole program, and why.
#[allow(clippy::type_complexity)]
fn solved(
    cx: &mut Ctx,
    tables: &mut Tables,
    above: &[DefId],
    gone: &FxHashSet<DefId>,
) -> Result<(stores::Taken, crate::value_params::Taken), &'static str> {
    if runs_code::generated_bodies(cx) != tables.stores.generated {
        return Err("other bodies of generated functions");
    }
    crate::body::lazy_std::prepare_walk(cx);
    if stores::std_walked(cx) != tables.stores.std_walked {
        return Err("other functions of std");
    }
    let kept = |of: &FxHashSet<DefId>| of.difference(gone).copied().collect();
    (cx.runs_code, cx.reaches_writes) = (kept(&tables.runs_code), kept(&tables.reaches_writes));
    let stores = tables.stores.take(cx, gone);
    tables.stores.solve(cx, above);
    let fns: Vec<(DefId, &FnDef)> = (above.iter())
        .filter_map(|d| match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => Some((*d, f)),
            _ => None,
        })
        .collect();
    let calls = let_borrow::Checking(cx);
    let value_params = tables.value_params.solve_again(&fns, gone, &calls);
    let Some(value_params) = value_params else {
        tables.stores.put_back(stores);
        return Err("a method says something else to who chooses it at run time");
    };
    Ok((stores, value_params))
}

/// Are `tables` those of the whole program?
fn compare(cx: &Ctx, tables: &Tables) {
    let mut twin = cx.clone();
    let whole = Tables::found(&mut twin);
    let differs = (tables.stores.differs(&whole.stores))
        .or_else(|| tables.value_params.differs(&whole.value_params));
    if let Some(what) = differs {
        panic!("ICE: made again above an edit alone, {what}");
    }
    let same = [
        ("runs code", cx.runs_code == twin.runs_code),
        (
            "reaches one that writes",
            cx.reaches_writes == twin.reaches_writes,
        ),
        ("may be replaced", tables.replaced == whole.replaced),
        ("may be written", tables.written == whole.written),
        ("hooks", cx.hooked_classes == twin.hooked_classes),
    ];
    for (what, same) in same {
        assert!(
            same,
            "ICE: the answers of what {what}, made again above an edit alone, aren't the program's"
        );
    }
}
