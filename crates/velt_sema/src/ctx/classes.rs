//! The class hierarchy as the checking context sees it.

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::units::asked::Question;

/// The defs that are object types (`DefInfo::Adt`) among the first `scanned` defs: what a search
/// for a class's subclasses looks through instead of every def (functions and closures are most
/// of them). A def's kind of info is fixed when it is made, so the list only grows.
#[derive(Clone, Default)]
pub(crate) struct AdtDefs {
    scanned: usize,
    adts: Vec<DefId>,
    /// How many of them were asked whether they inherit a static field, and whether one does.
    static_heirs: (usize, bool),
}

/// The classes below a class, deepest first, each with the method its vtable calls at a slot
/// (`Ctx::classes_below`).
pub(crate) type ClassesBelow = std::rc::Rc<[(DefId, DefId)]>;

impl Ctx<'_> {
    /// Is `i` an implementation by a type the program loads ([`Self::loads_def`])? For what a
    /// checked body asks of the values of an interface: by units std's unit has the
    /// implementations of every std class.
    pub(crate) fn loads_impl(&self, i: &crate::hir::ImplDef) -> bool {
        match self.ty.kind(i.ty) {
            TyKind::Adt(d, _) => self.loads_def(*d),
            _ => true,
        }
    }

    /// May a value of the program's be of the type of implementation `i`? No only once it is known
    /// that the program doesn't have the type (`lazy_std::exists`): for the passes that must see
    /// every value there may be, a module demanded while the bodies were checked included.
    pub(crate) fn has_impl(&self, i: &crate::hir::ImplDef) -> bool {
        match self.ty.kind(i.ty) {
            TyKind::Adt(d, _) => crate::body::lazy_std::exists(self, *d) || self.loads_def(*d),
            _ => true,
        }
    }

    /// The definitions after those of std's unit, in a check by units; otherwise every one, std's
    /// too. For the answer to `q`.
    pub(crate) fn defs_past_std_unit(&self, q: Question) -> impl Iterator<Item = DefId> {
        self.ask(q);
        let first = match self.units_stage {
            crate::units::Stage::App => self.unit_base,
            _ => 0,
        };
        (first..self.info.len() as u32).map(DefId)
    }

    /// The definitions of the program and its packages, and in a check of a whole program std's too:
    /// of std's unit those of a package checked with it, told by the unit's summary, so that none of
    /// std's is decoded. For the answer to `q`.
    pub(crate) fn defs_outside_std_unit(&self, q: Question) -> impl Iterator<Item = DefId> + '_ {
        let of_package = |i: &u32| {
            let place = self.unit_sums.places.get(*i as usize);
            place.is_none_or(|(_, m)| self.modules.get(m as usize).is_some_and(|m| !m.is_std))
        };
        let first = self.defs_past_std_unit(q).next().map_or(0, |d| d.0);
        let packages = (0..first).filter(of_package).map(DefId);
        packages.chain(self.defs_past_std_unit(q))
    }

    /// The classes that declare the method `q` is about themselves, in definition order. By units,
    /// those of std's unit as its summary lists them (`units::Summaries`), instead of reading each
    /// of the unit's definitions, which decodes it.
    ///
    /// Found again when definitions were added since; asked each time, as each body that asks is
    /// noted.
    pub(crate) fn classes_declaring(&mut self, q: Question) -> Vec<DefId> {
        self.ask(q);
        let n = self.info.len();
        let of_unit = match q {
            Question::ValueOf if self.value_of_classes.0 == n => {
                return self.value_of_classes.1.clone();
            }
            Question::ToPrimitive if self.to_primitive_classes.0 == n => {
                return self.to_primitive_classes.1.clone();
            }
            Question::ValueOf => &self.unit_sums.value_of_classes,
            Question::ToPrimitive => &self.unit_sums.primitive_classes,
            _ => unreachable!("ICE: no classes are kept for {q:?}"),
        };
        let mut found = match self.units_stage {
            crate::units::Stage::App => of_unit.clone(),
            _ => vec![],
        };
        let own = self.defs_past_std_unit(q);
        found.extend(own.filter(|&d| self.declares(d, q)));
        match q {
            Question::ValueOf => self.value_of_classes = (n, found.clone()),
            _ => self.to_primitive_classes = (n, found.clone()),
        }
        found
    }

    /// Does class `d` itself declare the method `q` is about?
    fn declares(&self, d: DefId, q: Question) -> bool {
        let name = match q {
            Question::ValueOf => "valueOf",
            _ => "[Symbol.toPrimitive]",
        };
        self.adt(d)
            .is_some_and(|a| a.kind == AdtKind::Class && a.methods.contains_key(name))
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

    /// The object types not asked yet whether they inherit a static field of a class of the
    /// program, or `None` when one asked before does (`Ctx::note_static_heirs`).
    pub(crate) fn static_heirs_to_ask(&self) -> Option<Vec<DefId>> {
        let adts = self.adt_defs().clone();
        let (asked, found) = self.adt_defs.borrow().static_heirs;
        (!found).then(|| adts[asked..].to_vec())
    }

    /// Of the object types there are, all asked now, whether one inherits a static field.
    pub(crate) fn note_static_heirs(&self, found: bool) {
        let mut memo = self.adt_defs.borrow_mut();
        memo.static_heirs = (memo.adts.len(), found);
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

    /// A class's fields start with those of its base. The storage of a
    /// `Map` or `Set` is not an enumerable property of a subclass.
    pub(crate) fn collection_fields(&self, d: DefId) -> usize {
        let mut cur = self.adt(d).and_then(|a| a.base);
        for _ in 0..64 {
            let Some(TyKind::Adt(base, _)) = cur.map(|b| self.ty.kind(b)) else {
                break;
            };
            let Some(a) = self.adt(*base) else { break };
            if self.modules[a.module].is_std
                && [self.prelude_adt("Map"), self.prelude_adt("Set")].contains(&Some(*base))
            {
                return a.fields.len();
            }
            cur = a.base;
        }
        0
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
