//! What the check of a body asks of the whole program (#7066): which classes extend one, which
//! values an interface holds, whether anything is a proxy. A unit is checked before any program is
//! known, so the answer its body was checked with is that of the unit alone. Each such answer is
//! noted with the body ([`Ctx::ask`]), and a program whose answer is another ([`Question::changed`])
//! has the body checked again for it (`super::glue`). So a unit never takes "no" for a program that
//! says "yes".
//!
//! A new question of this kind is a new [`Question`]: what gives the definitions of the whole
//! program to a body's check ([`Ctx::classes_asked`], [`Ctx::types_asked`],
//! [`Ctx::impls_asked`]) takes one, and `changed` has a line for each. Its test is a program that
//! comes out wrong with the question left unheard (`planted`, `veltc/tests/units_questions.rs`).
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
use crate::units::{kind, Stage, NO_MODULE};

mod planted;

/// A question of the whole program, asked by the check of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Question {
    /// Does the program load `Proxy`, and may a value be one (`FnCx::uses_proxy`)?
    Proxy,
    /// May a value be a typed proxy: does the program construct one, or see an object as another
    /// type's (`FnCx::program_makes_proxies`)? Asked where [`Question::Proxy`] says yes, which a
    /// body of `Proxy`'s own modules is told in every program that has them.
    TypedProxies,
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
    /// Which classes declare a `valueOf` ([`Ctx::classes_declaring`])?
    ValueOf,
    /// Which classes declare a `[Symbol.toPrimitive]` ([`Ctx::classes_declaring`])?
    ToPrimitive,
    /// Which classes declare a `toJSON` that may throw?
    ToJson,
    /// Does the program declare an interface?
    Interfaces,
    /// What does the program's code do, of what `FnCx::program_facts` looks for (the traps of its
    /// proxies, getters and `toJSON` methods that throw, methods taken with their receiver)? The
    /// bits asked for, and the answer the body had shifted over them ([`Ctx::ask_facts`]).
    Facts(u32),
    /// Which types of objects and arrays does the program freeze ([`Ctx::freezes_objects`],
    /// `crate::freezable`)?
    Freezes,
    /// Which symbols does the program define a property with, and is it enumerable
    /// (`Ctx::hidden_keys`, `Ctx::brand_attrs`)?
    HiddenKeys,
    /// Which string keys does the program give `Object.defineProperty` (`Ctx::adds_props`)?
    AddedKeys,
    /// Does the program call a generator's `throw` (`Ctx::throws_into_generators`)?
    GeneratorThrow,
    /// Does the program call `Object.create(null)` (`Ctx::has_null_prototypes`)?
    NullPrototype,
    /// Does the program read a `constructor` (`Ctx::reads_constructors`)?
    Constructor,
    /// Does the program define accessors, which a record may hold (`Ctx::defines_accessors`)?
    RecordAccessors,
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
        13 => ValueOf,
        14 => ToPrimitive,
        15 => ToJson,
        16 => Interfaces,
        17 => Facts(all),
        18 => Freezes,
        7 => HiddenKeys,
        8 => AddedKeys,
        9 => GeneratorThrow,
        10 => NullPrototype,
        11 => Constructor,
        12 => RecordAccessors,
        19 => TypedProxies,
    }
}

impl Question {
    /// Is the program's answer another than the unit's, which its function `d` was checked with?
    fn changed(self, cx: &Ctx, d: DefId, own: &OwnTypes) -> bool {
        let changed = self.answer_differs(cx, d, own);
        if changed && cfg!(debug_assertions) {
            return !planted::unheard(self, cx, d);
        }
        changed
    }

    /// Is it about the classes and interfaces there are?
    fn is_of_types(self) -> bool {
        use Question as Q;
        matches!(
            self,
            Q::Classes
                | Q::Subclasses(_)
                | Q::Implementers(_)
                | Q::ValueOf
                | Q::ToPrimitive
                | Q::ToJson
                | Q::Interfaces
        )
    }

    fn answer_differs(self, cx: &Ctx, d: DefId, own: &OwnTypes) -> bool {
        match self {
            Question::Proxy => super::glue::proxy_differs(cx, d),
            Question::TypedProxies => {
                cx.object_impls.views.expected || cx.object_copies.makes_proxies != Some(false)
            }
            Question::Subclasses(c) => own.bases.contains(&c),
            Question::Implementers(i) => {
                (own.ifaces.iter()).any(|&x| x == i || cx.iface_extends_def(x, i, 0))
            }
            Question::Classes => own.classes,
            Question::Symbols => cx.modules.iter().any(|m| !m.is_std),
            Question::InKeys => !cx.in_keys.is_empty(),
            Question::ValueOf => own.declares("valueOf"),
            Question::ToPrimitive => own.declares("[Symbol.toPrimitive]"),
            Question::ToJson => own.declares("toJSON"),
            Question::Interfaces => own.interfaces,
            Question::Freezes => !cx.objects.frozen_keys.is_empty(),
            Question::Facts(asked) => {
                let now = cx.object_copies.trap_proxies.unwrap_or(u16::MAX);
                facts(asked as u16, now) != asked
            }
            Question::HiddenKeys => {
                (cx.objects.brands.sites.iter()).any(|b| !cx.in_first_unit(b.module))
            }
            Question::AddedKeys => {
                (cx.objects.brands.added.iter()).any(|(m, _)| !cx.in_first_unit(*m))
            }
            Question::GeneratorThrow => cx.gen_throw,
            Question::NullPrototype => cx.objects.null_proto_records,
            Question::Constructor => cx.objects.ctor_reads,
            Question::RecordAccessors => cx.objects.record_accessors,
            Question::Pass => false,
        }
    }
}

/// What the program's own types add to the answers, of its definitions below `seen`.
#[derive(Clone, Default)]
pub(crate) struct OwnTypes {
    seen: u32,
    impls: usize,
    /// The classes of the unit that a class of the program extends, through any number of others.
    bases: FxHashSet<DefId>,
    /// The interfaces the program has an implementation of, or extends.
    ifaces: FxHashSet<DefId>,
    /// It has a class whose objects an `any` may hold: no other is asked for ([`Question::Classes`]).
    classes: bool,
    /// It has an interface.
    interfaces: bool,
    /// Those of [`NAMES`] that a class of it declares.
    names: Vec<&'static str>,
}

/// The methods whose classes a body asks for by name.
const NAMES: [&str; 3] = ["valueOf", "[Symbol.toPrimitive]", "toJSON"];

impl OwnTypes {
    /// Of all definitions there are.
    fn of(cx: &Ctx) -> OwnTypes {
        let mut own = OwnTypes::default();
        own.add(cx);
        own
    }

    /// Adds the definitions made since.
    fn add(&mut self, cx: &Ctx) {
        let first = cx.unit_base.max(cx.both_std_end).max(self.seen);
        self.seen = cx.info.len() as u32;
        let never = crate::body::expr::object_own::never_dynamic(cx);
        for i in first..self.seen {
            match &cx.info[i as usize] {
                DefInfo::Adt(a) if a.kind == AdtKind::Class => {
                    self.classes |= !a.c_type && !never.contains(&DefId(i));
                    for name in NAMES {
                        if a.methods.contains_key(name) && !self.names.contains(&name) {
                            self.names.push(name);
                        }
                    }
                    let mut base = a.base;
                    while let Some(TyKind::Adt(b, _)) = base.map(|b| cx.ty.kind(b)) {
                        if !self.bases.insert(*b) {
                            break;
                        }
                        base = cx.adt(*b).and_then(|b| b.base);
                    }
                }
                DefInfo::Iface(_) => {
                    self.interfaces = true;
                    self.ifaces.insert(DefId(i));
                }
                _ => {}
            }
        }
        let first = (cx.unit_sums.impls as usize).max(self.impls);
        self.impls = cx.impls.len();
        let added = cx.impls.iter().skip(first);
        self.ifaces.extend(added.map(|i| i.iface));
    }

    fn declares(&self, name: &str) -> bool {
        self.names.contains(&name)
    }
}

/// [`Question::Facts`]' number for the bits `mask` of `all`.
fn facts(mask: u16, all: u16) -> u32 {
    u32::from(mask) | u32::from(all & mask) << 16
}

/// The unit's functions whose bodies asked a question the program answers otherwise. Asked once the
/// program's bodies are checked.
pub(crate) fn answered_otherwise(cx: &mut Ctx) -> Vec<DefId> {
    let asks = |qs: &Vec<Question>| qs.iter().any(|q| matches!(q, Question::Facts(_)));
    if cx.unit_sums.asked.values().any(asks) {
        crate::body::settle_program_facts(cx);
    }
    // Found once, for [`Question::TypedProxies`].
    cx.program_constructs_proxies();
    let cx = &*cx;
    if cfg!(debug_assertions) {
        planted::say_asked(cx);
    }
    let own = OwnTypes::of(cx);
    let changed = |d: DefId, qs: &[Question]| qs.iter().any(|q| q.changed(cx, d, &own));
    let mut out: Vec<DefId> = (cx.unit_sums.asked.iter())
        .filter(|(d, qs)| changed(**d, qs))
        .map(|(d, _)| *d)
        .collect();
    out.sort_unstable();
    out
}

/// Did a body ask about the types of the program, in the check `cx` goes on from or since, what the definitions
/// from the first `types` on and the implementations from the first `impls` on answer otherwise?
pub(crate) fn answered_otherwise_since(cx: &Ctx, (types, impls): (u32, usize)) -> bool {
    let asked = cx.for_reload.types_asked.borrow();
    if asked.is_empty() || (cx.info.len() as u32, cx.impls.len()) == (types, impls) {
        return false;
    }
    let mut own = OwnTypes {
        seen: types,
        impls,
        ..OwnTypes::default()
    };
    own.add(cx);
    // (One interface more is another answer only where the program had none.)
    let of_program =
        |i: u32| matches!(&cx.info[i as usize], DefInfo::Iface(i) if !cx.scopes[i.module].is_std);
    own.interfaces = own.interfaces && !(cx.unit_base..types).any(of_program);
    // (No answer about types is asked of a function.)
    asked
        .iter()
        .any(|q| q.answer_differs(cx, DefId(types), &own))
}

/// Did the unit's function `d` ask one ([`answered_otherwise`])? Asked while bodies are checked, of
/// each function of the unit whose errors one of them needs: the program's types are looked through
/// once.
pub(crate) fn is_answered_otherwise(cx: &mut Ctx, d: DefId) -> bool {
    let Some(qs) = cx.unit_sums.asked.get(&d) else {
        return false;
    };
    let settled = cx.object_copies.trap_proxies.is_some();
    let facts = !settled && qs.iter().any(|q| matches!(q, Question::Facts(_)));
    let proxies = qs.contains(&Question::TypedProxies);
    if facts {
        crate::body::settle_program_facts(cx);
    }
    if proxies {
        cx.program_constructs_proxies();
    }
    let mut own = std::mem::take(&mut cx.units_walk.own);
    own.add(cx);
    let qs = &cx.unit_sums.asked[&d];
    let changed = qs.iter().any(|q| q.changed(cx, d, &own));
    cx.units_walk.own = own;
    changed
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
    if !cx.makes_unit() && !cx.checks_std_first() {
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
        if self.body_records.is_some() && q.is_of_types() {
            self.for_reload.types_asked.borrow_mut().insert(q);
        }
        let noted = match self.units_stage {
            Stage::Std => true,
            // In one context std's bodies are checked with the program's modules there, and its
            // `Proxy` and what makes proxies, but none of its types.
            Stage::Both => {
                self.checks_std_first() && !matches!(q, Question::Proxy | Question::TypedProxies)
            }
            Stage::App => self.makes_unit(),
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

    /// The bits `mask` of `all`, what `FnCx::program_facts` found of the program.
    pub(crate) fn ask_facts(&self, mask: u16, all: u16) -> u16 {
        self.ask(Question::Facts(facts(mask, all)));
        all & mask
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

    /// Does the program define accessors with `Object.defineProperty`, which a record may hold?
    pub(crate) fn defines_accessors(&self) -> bool {
        self.ask(Question::RecordAccessors);
        self.objects.record_accessors
    }

    /// Does the program freeze objects or arrays, a write of which throws?
    pub(crate) fn freezes_objects(&self) -> bool {
        self.ask(Question::Freezes);
        !self.objects.frozen_keys.is_empty()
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

    /// The types that aren't std's: the program's, those of packages in a unit before it, and the
    /// object types of that unit that the program has too. Told without reading one of the unit's
    /// definitions. In a check that is not by units, every definition from the unit's base on.
    pub(crate) fn own_types(&self) -> Vec<DefId> {
        let base = self.unit_base;
        let mut of_unit: Vec<DefId> = (self.shared_shapes.iter().copied())
            .filter(|d| d.0 < base)
            .collect();
        // Std's unit alone has none of a package, which its summary tells without a look at each.
        if self.units_stage == Stage::App && self.unit_sums.known.packages() {
            let places = self.unit_sums.places.iter().enumerate();
            of_unit.extend(
                (places.take(base as usize))
                    .filter(|(_, (k, m))| {
                        matches!(*k, kind::ADT | kind::IFACE)
                            && *m != NO_MODULE
                            && !self.modules[*m as usize].is_std
                    })
                    .map(|(i, _)| DefId(i as u32)),
            );
        }
        of_unit.sort_unstable();
        of_unit.dedup();
        of_unit.extend((base..self.info.len() as u32).map(DefId));
        of_unit
    }
}

#[cfg(test)]
#[path = "asked_tests.rs"]
mod tests;
