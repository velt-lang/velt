//! The passes that look at one body at a time, in a kept check's reload (`crate::kept_rules`): the soft moves,
//! what may be moved, the uses after a move, the shares and cells that come of them
//! (`crate::analysis::one_body_passes`).
//!
//! Each reads a function's body and record, those of the closures it makes, the types of its locals, and
//! signatures and modes of what it calls. A function the modes weren't asked of again has the kept check's body
//! and record (`crate::ownership::again`), so these passes would give it what they gave it then. So in a reload
//! they run for the functions asked again alone ([`ForReload::only`]), and the others are put as the kept check has
//! them after these passes ([`Block`]).
//!
//! What may be another beside is compared ([`Block::holds`]): what functions throw, which is inferred since the
//! modes, the types and implementations, and the module constants these passes keep for a part moved out of one,
//! the one thing two functions share here. Where that differs the passes go over the whole program.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, ExprKind as E, TyId};
use crate::kept_checks::surroundings;
use crate::kept_rules::{checks, differs, Asked};
use crate::ownership::again::Functions;
use crate::units::codec::content_of;
use crate::visit_ref;

thread_local! {
    /// Why this thread's last check ran them over the whole program; `None`: it didn't.
    static LEFT: RefCell<Option<&'static str>> = const { RefCell::new(Some(NONE_KEPT)) };
}

const NONE_KEPT: &str = "no answers are kept";

/// Why this thread's last check ran these passes over the whole program, once: `None`, it didn't.
pub(crate) fn left() -> Option<&'static str> {
    LEFT.replace(Some(NONE_KEPT))
}

/// What these passes made of the kept check's program.
pub(crate) struct Block<'m> {
    /// What each function threw when they began.
    throws: Vec<Option<TyId>>,
    surroundings: [u64; 3],
    /// Every definition as they left it.
    after: Functions<'m>,
    /// The constants they kept.
    consts: Vec<DefId>,
}

fn throws(cx: &Ctx) -> Vec<Option<TyId>> {
    (0..cx.info.len())
        .map(|i| match &cx.info[i] {
            DefInfo::Fn(f) => f.throws,
            _ => None,
        })
        .collect()
}

/// Runs `passes`: over the whole program, or for the functions of a reload that were asked again.
pub(crate) fn run(cx: &mut Ctx, passes: fn(&mut Ctx)) {
    match &cx.rules {
        Asked::On(_, types, waiting) => {
            let (types, waiting) = (*types, waiting.clone());
            let (throws, around) = (throws(cx), surroundings(cx, types));
            let (reported, defs, kept) = (cx.diags.len(), cx.defs.len(), cx.kept_consts.len());
            passes(cx);
            if (cx.diags.len(), cx.defs.len()) != (reported, defs) {
                return;
            }
            let waits = || waiting.load(Ordering::Relaxed);
            // Taken, not copied: another copy of what was written is 20 MB for a moment.
            let mut after = Functions {
                defs: std::mem::take(&mut cx.defs),
                info: std::mem::take(&mut cx.info),
            };
            // Over what the modes left: what is as it was is there once. The bodies written out: a save reads
            // each once at most, and they are 2,400 of a large program.
            let shared = (after.defs)
                .write_out_changed(&waits, |now, was| content_of(now) == content_of(was))
                && (after.info)
                    .share_changed(&waits, |now, was| content_of(now) == content_of(was));
            // What is written from here on is written over these, here as in a reload.
            (cx.defs, cx.info) = match shared {
                true => (after.defs.clone(), after.info.clone()),
                false => return (cx.defs, cx.info) = (after.defs, after.info),
            };
            let consts = cx.kept_consts[kept..].to_vec();
            // (Nobody else has the rules while they are made.)
            if let Asked::On(rules, ..) = &mut cx.rules {
                if let Some(rules) = Rc::get_mut(rules) {
                    rules.keep_block(Block {
                        throws,
                        surroundings: around,
                        after,
                        consts,
                    });
                }
            }
        }
        Asked::ByToo(rules, _, asked) => {
            let (rules, asked) = (rules.clone(), asked.clone());
            let done = match rules.block() {
                Some(block) => {
                    let twin = checks().then(|| cx.clone());
                    let done = block.again(cx, &asked, rules.types(), passes);
                    if let (Ok(()), Some(mut twin)) = (&done, twin) {
                        passes(&mut twin);
                        if let Some(what) = differs(cx, &twin) {
                            panic!("ICE: the passes over one body at a time gave another program for the functions asked again alone: {what}");
                        }
                    }
                    done
                }
                None => Err(NONE_KEPT),
            };
            LEFT.set(done.err());
            if let Err(why) = done {
                crate::timings::say(|| format!("one body at a time over the whole program: {why}"));
                passes(cx);
            }
        }
        _ => passes(cx),
    }
}

impl<'m> Block<'m> {
    /// Forgets what was read back of the bodies (`DefTable::put_away`).
    ///
    /// # Safety
    ///
    /// As there: nobody reads one now.
    pub(crate) unsafe fn put_away(&self) {
        // SAFETY: the caller's.
        unsafe { self.after.defs.put_away() }
    }

    /// Why the others may be given something else now, if they may.
    fn holds(&self, cx: &Ctx, asked: &FxHashSet<DefId>, types: usize) -> Result<(), &'static str> {
        if crate::error_count(cx) > 0 {
            return Err("something is reported");
        }
        if cx.defs.len() != self.throws.len() {
            return Err("other definitions");
        }
        let thrown = throws(cx);
        let other = |(i, (a, b)): (usize, (&Option<TyId>, &Option<TyId>))| {
            a != b && !asked.contains(&DefId(i as u32))
        };
        if self.throws.iter().zip(&thrown).enumerate().any(other) {
            return Err("what a function throws");
        }
        if surroundings(cx, types) != self.surroundings {
            return Err("other types, implementations or function values");
        }
        // The function that kept one may be an edited one, or need it no longer.
        let names = |d: &DefId| {
            let named = |def: &Option<Def>| {
                let mut hit = false;
                if let Some(Def::Fn(f)) = def {
                    visit_ref::exprs(&f.body.block, &mut |e| {
                        hit |= matches!(e.kind, E::Global(g) if self.consts.contains(&g));
                    });
                }
                hit
            };
            named(&cx.defs[d.0 as usize]) || named(&self.after.defs[d.0 as usize])
        };
        match !self.consts.is_empty() && asked.iter().any(names) {
            true => Err("a constant a moved part keeps"),
            false => Ok(()),
        }
    }

    /// `passes` for the functions `asked` alone, the others as they were left in the kept check. `Err`, and `cx`
    /// as it was: over the whole program, and why.
    fn again(
        &self,
        cx: &mut Ctx<'m>,
        asked: &[DefId],
        types: usize,
        passes: fn(&mut Ctx),
    ) -> Result<(), &'static str> {
        let set: Rc<FxHashSet<DefId>> = Rc::new(asked.iter().copied().collect());
        self.holds(cx, &set, types)?;
        let entries = |cx: &Ctx<'m>| -> Vec<(usize, Option<Def>, DefInfo<'m>)> {
            let of = set.iter().map(|d| d.0 as usize);
            of.map(|i| (i, cx.defs[i].clone(), cx.info[i].clone()))
                .collect()
        };
        let put = |cx: &mut Ctx<'m>, entries: Vec<(usize, Option<Def>, DefInfo<'m>)>| {
            for (i, def, info) in entries {
                (cx.defs[i], cx.info[i]) = (def, info);
            }
        };
        let was = entries(cx);
        let sizes = |cx: &Ctx| (cx.diags.len(), cx.kept_consts.len(), cx.made.consts.len());
        let before = sizes(cx);
        cx.for_reload.only = Some(set.clone());
        passes(cx);
        cx.for_reload.only = None;
        // What it reports is reported by the whole too, with what it finds elsewhere; a constant it keeps is
        // another's too.
        if sizes(cx) != before || cx.defs.len() != self.throws.len() {
            cx.diags.truncate(before.0);
            cx.kept_consts.truncate(before.1);
            cx.made.consts.truncate(before.2);
            put(cx, was);
            return Err("something is reported, or a constant kept");
        }
        // Of the entries written since the modes those of the functions asked, and all that are no functions
        // (which these passes don't write): the others' are the kept check's.
        let now = entries(cx);
        let others: Vec<(usize, DefInfo<'m>)> = (cx.info.wrote().0.iter())
            .map(|&i| (i as usize, &cx.info[i as usize]))
            .filter(|(_, info)| !matches!(info, DefInfo::Fn(_)))
            .map(|(i, info)| (i, info.clone()))
            .collect();
        (cx.defs, cx.info) = (self.after.defs.clone(), self.after.info.clone());
        put(cx, now);
        for (i, info) in others {
            // (One these passes kept stays so.)
            if !self.consts.contains(&DefId(i as u32)) {
                cx.info[i] = info;
            }
        }
        cx.kept_consts.extend(&self.consts);
        cx.made.consts.extend(&self.consts);
        crate::timings::say(|| format!("kept: one body at a time, for {} functions", set.len()));
        Ok(())
    }
}
