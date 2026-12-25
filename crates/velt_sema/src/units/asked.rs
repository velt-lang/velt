//! What the check of a body asks of the whole program (#7066): which classes extend one, which
//! values an interface holds, whether anything is a proxy. A unit is checked before any program is
//! known, so the answer its body was checked with is that of the unit alone. Each such answer is
//! noted with the body ([`Ctx::ask`]), and a program whose answer is another ([`Question::changed`])
//! has the body checked again for it (`super::glue`). So a unit never takes "no" for a program that
//! says "yes".
//!
//! A new question of this kind is a new [`Question`]: what gives the definitions of the whole
//! program to a body's check ([`Ctx::classes_asked`], [`Ctx::types_asked`],
//! [`Ctx::impls_asked`]) takes one, and `changed` has a line for each.
//!
//! What a body leaves open instead, for the program to settle, is not asked:
//!
//! | question | how a unit's body leaves it open |
//! |---|---|
//! | which method an override runs | the slot, added to the unit's calls (`super::std_calls`) |
//! | the defaults an override fills | the filling slot, added likewise |
//! | how a method takes its parameters | the modes as declared, raised beside the unit (`super::modes`, `super::raised`) |
//! | what a call through a slot or an `any` throws | inferred with the program (`throws::std_callers`), and a body that gave a type those errors is checked again (`Summaries::typed_throws`) |
//! | what a type argument holds, or is as JSON | asked of each use of the function (`Summaries::json_needs`) |
//! | what a call through a slot does with module state | asked when the slot's methods are known (`Summaries::state_facts`) |
//! | which generated code there is | made for the program (`generated::demand`) |
//!
//! And what is part of a unit's key, so that a program with another answer has another unit: the
//! flags of the source scans, the target and the build's conditions (`super::disk`).

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, TyKind};
use crate::units::Stage;

/// A question of the whole program, asked by the check of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Question {
    /// Does the program load `Proxy`, and may a value be one (`FnCx::uses_proxy`)?
    Proxy,
    /// Which classes extend this one?
    Subclasses(DefId),
    /// Which types implement this interface, or one that extends it?
    Implementers(DefId),
    /// Which classes are there?
    Classes,
    /// Which symbols name a member of the program's types (`Ctx::symbol_members`)?
    Symbols,
    /// Which keys does the program test with `in` (`Ctx::in_keys`)?
    InKeys,
    /// Which symbols does the program define a property with that isn't enumerable
    /// (`Ctx::hidden_keys`)?
    HiddenKeys,
    /// Which string keys does the program give `Object.defineProperty` (`Ctx::adds_props`)?
    AddedKeys,
    /// Does the program call a generator's `throw` (`Ctx::throws_into_generators`)?
    GeneratorThrow,
    /// Does the program call `Object.create(null)` (`Ctx::has_null_prototypes`)?
    NullPrototype,
    /// Does the program read a `constructor` (`Ctx::reads_constructors`)?
    Constructor,
    /// Asked by a pass over the program after the bodies: such an answer is no part of a body, and
    /// each check runs its passes itself.
    Pass,
}

crate::units::codec::enums! {
    Question {
        0 => Proxy,
        1 => Subclasses(class),
        2 => Implementers(iface),
        3 => Classes,
        4 => Symbols,
        5 => InKeys,
        6 => Pass,
        7 => HiddenKeys,
        8 => AddedKeys,
        9 => GeneratorThrow,
        10 => NullPrototype,
        11 => Constructor,
    }
}

impl Question {
    /// Is the program's answer another than the unit's, which its function `d` was checked with?
    fn changed(self, cx: &Ctx, d: DefId, own: &OwnTypes) -> bool {
        match self {
            Question::Proxy => super::glue::proxy_differs(cx, d),
            Question::Subclasses(c) => own.bases.contains(&c),
            Question::Implementers(i) => {
                (own.ifaces.iter()).any(|&x| x == i || cx.iface_extends_def(x, i, 0))
            }
            Question::Classes => own.classes,
            Question::Symbols => cx.modules.iter().any(|m| !m.is_std),
            Question::InKeys => !cx.in_keys.is_empty(),
            Question::HiddenKeys => {
                (cx.objects.brands.sites.iter()).any(|b| !cx.in_first_unit(b.module))
            }
            Question::AddedKeys => {
                (cx.objects.brands.added.iter()).any(|(m, _)| !cx.in_first_unit(*m))
            }
            Question::GeneratorThrow => cx.gen_throw,
            Question::NullPrototype => cx.objects.null_proto_records,
            Question::Constructor => cx.objects.ctor_reads,
            Question::Pass => false,
        }
    }
}

/// What the program's own types add to the answers.
struct OwnTypes {
    /// The classes of the unit that a class of the program extends, through any number of others.
    bases: FxHashSet<DefId>,
    /// The interfaces the program has an implementation of, or extends.
    ifaces: FxHashSet<DefId>,
    /// It has a class.
    classes: bool,
}

impl OwnTypes {
    fn of(cx: &Ctx) -> OwnTypes {
        let (mut bases, mut ifaces) = (FxHashSet::default(), FxHashSet::default());
        let mut classes = false;
        for i in cx.unit_base.max(cx.both_std_end)..cx.info.len() as u32 {
            match &cx.info[i as usize] {
                DefInfo::Adt(a) => {
                    classes |= a.kind == AdtKind::Class;
                    let mut base = a.base;
                    while let Some(TyKind::Adt(b, _)) = base.map(|b| cx.ty.kind(b)) {
                        if !bases.insert(*b) {
                            break;
                        }
                        base = cx.adt(*b).and_then(|b| b.base);
                    }
                }
                DefInfo::Iface(_) => _ = ifaces.insert(DefId(i)),
                _ => {}
            }
        }
        let added = cx.impls.iter().skip(cx.unit_sums.impls as usize);
        ifaces.extend(added.map(|i| i.iface));
        OwnTypes {
            bases,
            ifaces,
            classes,
        }
    }
}

/// The unit's functions whose bodies asked a question the program answers otherwise.
pub(crate) fn answered_otherwise(cx: &Ctx) -> Vec<DefId> {
    let own = OwnTypes::of(cx);
    let changed = |d: DefId, qs: &[Question]| qs.iter().any(|q| q.changed(cx, d, &own));
    let mut out: Vec<DefId> = (cx.unit_sums.asked.iter())
        .filter(|(d, qs)| changed(**d, qs))
        .map(|(d, _)| *d)
        .collect();
    out.sort_unstable();
    out
}

/// Did the unit's function `d` ask one ([`answered_otherwise`])?
pub(crate) fn is_answered_otherwise(cx: &Ctx, d: DefId) -> bool {
    let Some(qs) = cx.unit_sums.asked.get(&d) else {
        return false;
    };
    let own = OwnTypes::of(cx);
    qs.iter().any(|q| q.changed(cx, d, &own))
}

/// The questions asked since [`begin`], by the body being checked.
pub(crate) type Asking = std::cell::RefCell<BTreeSet<Question>>;

/// The check of a body begins: the questions so far are the body's around it, for [`end`].
pub(crate) fn begin(cx: &mut Ctx) -> BTreeSet<Question> {
    std::mem::take(cx.asking.get_mut())
}

/// The check of `d`'s body ended; `outer` is what [`begin`] gave.
pub(crate) fn end(cx: &mut Ctx, d: DefId, outer: BTreeSet<Question>) {
    let asked = std::mem::replace(cx.asking.get_mut(), outer);
    if cx.units_stage != Stage::Std && !cx.checks_std_first() {
        return;
    }
    match asked.is_empty() {
        true => _ = cx.unit_sums.asked.remove(&d),
        false => _ = cx.unit_sums.asked.insert(d, asked.into_iter().collect()),
    }
}

impl Ctx<'_> {
    /// Is std being checked in one context with the program, before it (`Stage::Both`)?
    fn checks_std_first(&self) -> bool {
        self.units && self.units_stage == Stage::Both && self.both_std_end == 0
    }

    /// The body being checked asks `q`.
    pub(crate) fn ask(&self, q: Question) {
        let noted = match self.units_stage {
            Stage::Std => true,
            // In one context std's bodies are checked with the program's modules there, and its
            // `Proxy`, but none of its types.
            Stage::Both => self.checks_std_first() && q != Question::Proxy,
            Stage::App => false,
        };
        if noted && q != Question::Pass {
            self.asking.borrow_mut().insert(q);
        }
    }

    /// The object type definitions there are ([`Ctx::adt_defs`]), for the answer to `q`.
    pub(crate) fn classes_asked(&self, q: Question) -> std::cell::Ref<'_, Vec<DefId>> {
        self.ask(q);
        self.adt_defs()
    }

    /// The implementations there are, for the answer to `q`.
    pub(crate) fn impls_asked(&self, q: Question) -> &[crate::hir::ImplDef] {
        self.ask(q);
        &self.impls
    }

    /// Does the program call a generator's `throw`, by which a `yield` of any may throw?
    pub(crate) fn throws_into_generators(&self) -> bool {
        self.ask(Question::GeneratorThrow);
        self.gen_throw
    }

    /// May a record have no prototype: does the program call `Object.create(null)`?
    pub(crate) fn has_null_prototypes(&self) -> bool {
        self.ask(Question::NullPrototype);
        self.objects.null_proto_records
    }

    /// Does the program read a `constructor`?
    pub(crate) fn reads_constructors(&self) -> bool {
        self.ask(Question::Constructor);
        self.objects.ctor_reads
    }

    /// The object types and interfaces that aren't std's ([`Ctx::own_types`]), for the answer to
    /// `q`.
    pub(crate) fn types_asked(&self, q: Question) -> Vec<DefId> {
        self.ask(q);
        self.own_types()
    }
}

#[cfg(test)]
#[path = "asked_tests.rs"]
mod tests;
