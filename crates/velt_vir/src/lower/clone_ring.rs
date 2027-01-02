//! Whether an explicit `clone()` of a value may go round through a function in it: an arrow in a
//! class field captured the object whose field it is. A function's type doesn't say what it
//! captured, so the program's closures are asked: a value can only hold itself this way where one
//! of them captured something the value may be, or hold (in generic code: anything). Elsewhere a value that holds a function
//! is copied without the transfer map (a scope for each `clone()` costs a small one a third more).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::kept::About;
use super::record::Overview;
use super::whole::Whole;
use super::Cx;

/// The types of what the program's own closures keep (one walk over the definitions, once): std's
/// closures are over the values it is given, which its types leave open.
pub(super) fn captured_types(hir: Whole<'_>, o: Overview<'_>) -> FxHashSet<TyId> {
    let mut out = FxHashSet::default();
    for d in hir.all_defs(o) {
        let hir::Def::Fn(f) = d else { continue };
        if velt_common::std_modules::is_std(&f.name) {
            continue;
        }
        for c in &f.captures {
            if matches!(c.mode, PassMode::Copy | PassMode::Owned) {
                out.insert(f.body.locals[c.inner.0 as usize].ty);
            }
        }
    }
    out
}

/// The kinds of objects a value may lead to.
#[derive(Default)]
struct Led {
    /// Classes, object types and enums, whatever their type arguments.
    adts: FxHashSet<DefId>,
    arrays: FxHashSet<TyId>,
    /// Any object.
    any: bool,
}

impl Led {
    fn meets(&self, other: &Led) -> bool {
        self.any
            || other.any
            || !self.adts.is_disjoint(&other.adts)
            || !self.arrays.is_disjoint(&other.arrays)
    }
}

impl Cx<'_> {
    /// May a value of `t` hold itself through what a function in it captured (module docs)?
    pub(super) fn clone_rings(&mut self, t: TyId) -> bool {
        let may = super::record::answer("clone_rings", t, |o| self.find_clone_rings(t, o));
        if self.glue_slots.keep_all {
            self.note_reader(About::Rings(t));
            self.rings.entry(t).or_insert(may);
        }
        may
    }

    /// The types asked about whose answer is another, now that closures capture other types.
    pub(super) fn other_rings(&mut self, o: Overview<'_>) -> Vec<About> {
        let mut asked: Vec<(TyId, bool)> = self.rings.iter().map(|(t, may)| (*t, *may)).collect();
        asked.sort_unstable();
        let mut out = vec![];
        for (t, was) in asked {
            let may = self.find_clone_rings(t, o);
            if may != was {
                self.rings.insert(t, may);
                out.push(About::Rings(t));
            }
        }
        out
    }

    fn find_clone_rings(&mut self, t: TyId, o: Overview<'_>) -> bool {
        if !self.reaches_fn(t) {
            return false;
        }
        let hir = self.hir;
        let captured: Vec<TyId> = (self.captured_types)
            .get_or_insert_with(|| captured_types(hir, o))
            .iter()
            .copied()
            .collect();
        let captured = self.led_to(captured);
        self.led_to(vec![t]).meets(&captured)
    }

    /// What values of the types `work` lead to, functions aside.
    fn led_to(&mut self, mut work: Vec<TyId>) -> Led {
        let mut led = Led::default();
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            let t = self.canon(t);
            if led.any || !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Dyn(d, _) if self.hir.function() == Some(d) => {}
                _ if self.is_dynamic(t) => led.any = true,
                TyKind::Dyn(d, _) => match self.implementor_tys(d) {
                    Some(tys) => work.extend(tys),
                    None => led.any = true,
                },
                TyKind::Closure(_) | TyKind::FnPtr { .. } => {}
                // Captured in generic code: whatever the program uses it with.
                TyKind::Param(..) | TyKind::Op(..) => led.any = true,
                TyKind::Array(e) => {
                    led.arrays.insert(t);
                    work.push(e);
                }
                TyKind::Shared(e) => work.push(e),
                TyKind::Promise(r, e) => work.extend([r, e]),
                TyKind::Adt(d, _) => {
                    led.adts.insert(d);
                    work.extend(self.part_types(t));
                    if !self.is_class(t) {
                        continue;
                    }
                    // An object of a class is one of its base's too.
                    if let hir::Def::Adt(a) = self.hir.def(d) {
                        work.extend(a.base);
                    }
                    if self.has_subclasses(d) {
                        match self.subclass_tys(d) {
                            Some(tys) => work.extend(tys),
                            None => led.any = true,
                        }
                    }
                }
                _ => work.extend(self.part_types(t)),
            }
        }
        led
    }
}
