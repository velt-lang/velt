//! The class hierarchy as the checking context sees it.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// The defs that are object types (`DefInfo::Adt`) among the first `scanned` defs: what a search
/// for a class's subclasses looks through instead of every def (functions and closures are most
/// of them). A def's kind of info is fixed when it is made, so the list only grows.
#[derive(Clone, Default)]
pub(crate) struct AdtDefs {
    scanned: usize,
    adts: Vec<DefId>,
    /// The base classes are resolved: no collection of modules is under way
    /// ([`Ctx::collected_classes`]).
    collected: bool,
    /// Of the first `placed` of `adts`, the classes below each class, directly or not, in
    /// definition order ([`Ctx::subclasses_of`]).
    below: FxHashMap<DefId, Vec<DefId>>,
    placed: usize,
}

/// The classes below a class, deepest first, each with the method its vtable calls at a slot
/// (`Ctx::classes_below`).
pub(crate) type ClassesBelow = std::rc::Rc<[(DefId, DefId)]>;

impl Ctx<'_> {
    /// The definitions after those of std's unit, in a check by units; otherwise every one, std's
    /// too.
    pub(crate) fn defs_past_std_unit(&self) -> impl Iterator<Item = DefId> {
        let first = match self.units_stage {
            crate::units::Stage::App => self.unit_base,
            _ => 0,
        };
        (first..self.info.len() as u32).map(DefId)
    }

    /// The classes that declare a method `name` themselves, in definition order. `of_unit`: those
    /// of std's unit, as its summary lists them (`units::Summaries`), taken in a check by units
    /// instead of reading each of the unit's definitions, which decodes it.
    pub(crate) fn classes_declaring(&self, name: &str, of_unit: Option<&[DefId]>) -> Vec<DefId> {
        let declares = |&d: &DefId| {
            self.adt(d)
                .is_some_and(|a| a.kind == AdtKind::Class && a.methods.contains_key(name))
        };
        let by_units = self.units_stage == crate::units::Stage::App;
        match of_unit.filter(|_| by_units) {
            Some(of_unit) => (of_unit.iter().copied())
                .chain(self.defs_past_std_unit().filter(declares))
                .collect(),
            None => (0..self.info.len() as u32)
                .map(DefId)
                .filter(declares)
                .collect(),
        }
    }

    /// The defs that are object types, by [`AdtDefs`] (made up to date first). Called again while
    /// a list it gave is still read (a search for subclasses asking whether a class has any), it
    /// gives the same list: no def can be made while the context is borrowed to read it.
    pub(crate) fn adt_defs(&self) -> std::cell::Ref<'_, Vec<DefId>> {
        if let Ok(mut memo) = self.adt_defs.try_borrow_mut() {
            let AdtDefs { scanned, adts, .. } = &mut *memo;
            // By units, std's as its unit's summary lists them: reading a definition decodes it.
            let places = match self.units_stage {
                crate::units::Stage::App => Some(&self.unit_sums.places),
                _ => None,
            };
            for i in *scanned..self.info.len() {
                let adt = match places.and_then(|p| p.get(i)) {
                    Some((kind, _)) => kind == crate::units::kind::ADT,
                    None => matches!(self.info[i], crate::defs::DefInfo::Adt(_)),
                };
                if adt {
                    adts.push(DefId(i as u32));
                }
            }
            *scanned = self.info.len();
        }
        std::cell::Ref::map(self.adt_defs.borrow(), |m| &m.adts)
    }

    /// The classes of the program's modules, or of those added to it, are collected (`done`), or
    /// about to be: until then a class's base may not be known.
    pub(crate) fn collected_classes(&mut self, done: bool) {
        let memo = self.adt_defs.get_mut();
        memo.collected = done;
        memo.below.clear();
        memo.placed = 0;
    }

    /// The classes that extend class `d`, directly or not, in definition order: one walk over the
    /// classes for all that ask, where each question went through every class of the program.
    pub(crate) fn subclasses_of(&self, d: DefId) -> Vec<DefId> {
        drop(self.adt_defs());
        let base = |c: DefId| {
            let base = self.adt(c).and_then(|a| a.base)?;
            self.class_of(base).map(|(b, _)| b)
        };
        // Not while modules are collected, nor while a list of the object types is read.
        if let Some(mut memo) = (self.adt_defs.try_borrow_mut().ok()).filter(|m| m.collected) {
            let AdtDefs {
                adts,
                below,
                placed,
                ..
            } = &mut *memo;
            crate::check_work::add_class_steps(adts.len() - *placed);
            for &s in &adts[*placed..] {
                let class = self.adt(s).is_some_and(|a| a.kind == AdtKind::Class);
                let mut cur = class.then(|| base(s)).flatten();
                for _ in 0..64 {
                    let Some(b) = cur else { break };
                    below.entry(b).or_default().push(s);
                    cur = base(b);
                }
            }
            *placed = adts.len();
            return below.get(&d).cloned().unwrap_or_default();
        }
        let adts = self.adt_defs();
        crate::check_work::add_class_steps(adts.len());
        (adts.iter().copied())
            .filter(|&s| {
                s != d
                    && self.adt(s).is_some_and(|a| a.kind == AdtKind::Class)
                    && self.class_extends(s, d)
            })
            .collect()
    }

    /// Is `t` a class instance type? Returns (class def, type args).
    pub fn class_of(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.ty.kind(t) {
            TyKind::Adt(d, args) if self.adt(*d).is_some_and(|a| a.kind == AdtKind::Class) => {
                Some((*d, args.clone()))
            }
            _ => None,
        }
    }

    /// Base class type of class instance type `t` (with `t`'s type args substituted).
    pub fn base_of(&mut self, t: TyId) -> Option<TyId> {
        let (d, args) = self.class_of(t)?;
        let base = self.adt(d)?.base?;
        Some(self.subst(base, &args))
    }

    /// Is class `sub` class `sup` or one of its (transitive) subclasses?
    pub fn class_extends(&self, sub: DefId, sup: DefId) -> bool {
        let mut cur = Some(sub);
        for _ in 0..64 {
            match cur {
                Some(d) if d == sup => return true,
                Some(d) => {
                    cur = self
                        .adt(d)
                        .and_then(|a| a.base)
                        .and_then(|b| self.class_of(b))
                        .map(|(d, _)| d)
                }
                None => return false,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::ctx::Ctx;
    use crate::defs::{AdtInfo, DefInfo};
    use crate::hir::{AdtKind, DefId, TyKind};

    fn class(name: &str, base: Option<crate::hir::TyId>) -> DefInfo<'static> {
        DefInfo::Adt(Box::new(AdtInfo {
            name: name.into(),
            qual_name: name.into(),
            kind: AdtKind::Class,
            module: 0,
            span: velt_common::Span::new(velt_common::FileId(0), 0, 0),
            generics: Default::default(),
            fields: vec![],
            own_fields_start: 0,
            redefined: vec![],
            base,
            methods: Default::default(),
            ctor: None,
            own_ctor: None,
            vtable: vec![],
            vslots: Default::default(),
            implements: vec![],
            has_dispose: false,
            statics: Default::default(),
            c_struct: false,
            c_type: false,
            decl: Default::default(),
        }))
    }

    /// The object type defs are brought up to date at each use: a class made after the first
    /// search for subclasses (a std module loaded, generated code) is found by the next one.
    #[test]
    fn object_type_defs_made_after_a_search_are_found_by_the_next() {
        let mut cx = Ctx::new(&[], 0);
        let span = velt_common::Span::new(velt_common::FileId(0), 0, 0);
        let a = cx.alloc_def(span, class("A", None));
        assert_eq!(*cx.adt_defs(), vec![a]);
        let a_ty = cx.ty.intern(TyKind::Adt(a, vec![]));
        let b = cx.alloc_def(span, class("B", Some(a_ty)));
        assert_eq!(*cx.adt_defs(), vec![a, b]);
        assert!(cx.class_extends(b, a));
        assert_eq!(cx.adt_defs().len(), 2);
        assert_eq!(b, DefId(a.0 + 1));
    }

    /// `has_subclass` looks through the object type defs; asked while a list of them is read
    /// (inside a search for subclasses), it reads the same list instead of failing to update it.
    #[test]
    fn has_subclass_reads_the_object_type_defs_while_they_are_read() {
        let mut cx = Ctx::new(&[], 0);
        let span = velt_common::Span::new(velt_common::FileId(0), 0, 0);
        let a = cx.alloc_def(span, class("A", None));
        let a_ty = cx.ty.intern(TyKind::Adt(a, vec![]));
        let b = cx.alloc_def(span, class("B", Some(a_ty)));
        let outer = cx.adt_defs();
        assert!(cx.has_subclass(a));
        assert!(!cx.has_subclass(b));
        assert_eq!(*outer, vec![a, b]);
    }
}
