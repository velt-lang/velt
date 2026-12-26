//! The object types that std's code and the program both have.
//!
//! An anonymous object type is one definition for everyone who writes its shape, and whoever is
//! checked first makes it: `{ value: any }` is std's by units (std's unit holds it whatever the
//! program does), where a whole-program check may never load the std code that has it. What the
//! program does with the objects of such a type (the keys they keep beside their type's, how they
//! are printed, frozen or written through an `any`) counts all the same, so the type is the
//! program's as soon as the program has the shape too: [`Ctx::note_shared_shape`] gives it the
//! program's module, by which every question tells whose a type is, and no question has to ask
//! for shared shapes.
//!
//! The program has a shape where it writes one (a literal, a cast, an alias, a field, what a type
//! operator gives: all are made by `Ctx::anon_def_with`), where it freezes an object of one, and
//! where a generic shape of its own has an instance of that shape: `{ value: T }` at `T = number`
//! is lowered as `{ value: number }`, which the program may write nowhere.

use rustc_hash::FxHashSet;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::extra_keys::alike::same_fields;
use crate::hir::DefId;
use crate::units::{kind, Stage, NO_MODULE};

impl Ctx<'_> {
    fn is_std_module(&self, m: usize) -> bool {
        self.modules.get(m).is_some_and(|m| m.is_std)
    }

    /// `module` has a type of the shape of the anonymous object def `d`: where std's code made it
    /// and `module` is not std's, the def, and the twin lowering sees for it, is `module`'s from
    /// now on.
    pub(crate) fn note_shared_shape(&mut self, d: DefId, module: usize) {
        if self.is_std_module(module) || !self.adt(d).is_some_and(|a| self.is_std_module(a.module))
        {
            return;
        }
        self.shared_shapes.insert(d);
        self.info.thaw_one(d.0 as usize);
        self.adt_mut(d).module = module;
        let readonly = self.readonly_twins.get(&d).map(|t| t.0);
        let twins = [readonly, self.array_twins.get(&d).copied()];
        for t in twins.into_iter().flatten() {
            self.note_shared_shape(t, module);
        }
        self.note_instances(d);
    }

    /// The anonymous object def `d` is new, or the program's now: the instances the program's
    /// generic shapes have among std's shapes are the program's.
    pub(crate) fn note_instances(&mut self, d: DefId) {
        let Some(a) = self.adt(d) else { return };
        let (own, generic) = (!self.is_std_module(a.module), !a.generics.names.is_empty());
        // The program's generic one with std's others, or std's other with the program's generic.
        if own != generic {
            return;
        }
        let names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
        let mut same: Vec<DefId> = (self.anon.iter())
            .filter(|(fields, &e)| e != d && named(fields, &names))
            .map(|(_, &e)| e)
            .collect();
        same.sort_unstable();
        for e in same {
            let Some(b) = self.adt(e) else { continue };
            let other = (
                !self.is_std_module(b.module),
                !b.generics.names.is_empty(),
                b.module,
            );
            if (other.0, other.1) == (own, generic) || other.0 != other.1 {
                continue;
            }
            let (of, instance) = if own { (d, e) } else { (e, d) };
            if same_fields(self, (of, &[]), (instance, &[]), &mut FxHashSet::default()) {
                let module = self.adt(of).map_or(self.root, |a| a.module);
                self.note_shared_shape(instance, module);
            }
        }
    }

    /// [`Self::note_instances`] for every shape there is: once the interfaces of fields alone,
    /// which are object types too, have their fields.
    pub(crate) fn settle_shared_shapes(&mut self) {
        let mut own: Vec<DefId> = (self.anon.iter())
            .filter(|(fields, _)| fields.iter().any(|f| self.has_type_params(f.ty)))
            .map(|(_, &d)| d)
            .filter(|&d| d.0 >= self.unit_base || self.shared_shapes.contains(&d))
            .collect();
        own.sort_unstable();
        for d in own {
            self.note_instances(d);
        }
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

/// Are these the fields `names`, in this order?
fn named(fields: &[ShapeField], names: &[String]) -> bool {
    fields.len() == names.len() && fields.iter().zip(names).all(|(f, n)| f.name == *n)
}

/// Is definition `d` std's (a function, a type or a module constant; a unit)? An object type the
/// program has too is not ([`Ctx::note_shared_shape`]).
pub(crate) fn std_def(cx: &Ctx, d: DefId) -> bool {
    // One of std's unit: told by the unit's summary, reading it would decode it.
    if cx.units_stage == crate::units::Stage::App && !cx.shared_shapes.contains(&d) {
        use crate::units::kind;
        match cx.unit_sums.places.get(d.0 as usize) {
            Some((kind::ENUM | kind::IFACE, _)) => return false,
            Some((_, m)) if m != crate::units::NO_MODULE => return cx.is_std_module(m as usize),
            _ => {}
        }
    }
    let module = match cx.info.get(d.0 as usize) {
        Some(DefInfo::Fn(f)) => f.module,
        Some(DefInfo::Adt(a)) => a.module,
        Some(DefInfo::Global(g)) => g.module,
        _ => return false,
    };
    cx.is_std_module(module)
}
