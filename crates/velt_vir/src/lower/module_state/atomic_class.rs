//! Classes whose objects count atomically, so that a module constant of one is read without the
//! module lock (fixed.rs) whatever the program does with the object: keeps it, boxes it into an
//! `any`, compares it, uses it as a key.
//!
//! A constant that holds an object is read by several tasks, and what they take out of its slot
//! is another reference to the one object: its count goes up and down on several threads. That
//! count is plain, which is what the module lock was there for. The classes of a *family*, a
//! class without a base with every class that extends it, are counted atomically instead, each
//! count the instruction a `shared<T>`'s box has, when nothing else about their objects needs one
//! thread at a time. A count is written where only the type is known, which may be a base of the
//! object's class, so the answer is one for the family, and it is asked of the classes as they are
//! declared, not of the types a generic one is used with:
//!
//! - some constant nothing assigns has a class of the family as its type: other families keep
//!   their plain counts;
//! - no class of it has a `dispose`;
//! - nothing marks the count word of its objects: they are no targets of weak references or
//!   keys of weak maps, not tracked by the cycle collector, not freezable, in no lock set, have
//!   no extra keys, and no proxy stands for them;
//! - their fields never change once the constructor is done: each is `#` or `readonly`, or the
//!   program writes no field by name; none is assigned outside constructors, or by a constructor
//!   after others may see the object; none is `weak` or kept out of line;
//! - each field's declared type has no count or an atomic one (a number, a boolean, a text, a
//!   `shared<T>`, `null`, a class of such a family), or is a function. A function's environment is
//!   counted plainly: a constant with one in it is read without the lock only while its functions
//!   last (lasting.rs), and only where its type says all its fields ([`Cx::whole_object`]).
//!
//! What the compiler can't see keeps the plain count and the lock: another type in a field (an
//! `any`, an interface, a list, an object type, a type parameter), `velt dev`, a program without
//! the executor, which has one thread and whose code stays as it is.

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, AdtKind, DefId, DynMemberKind, TyId, TyKind};

use crate::lower::record;
use crate::lower::std_defs::not_there::Mark;
use crate::lower::whole::Whole;
use crate::lower::Cx;

impl Cx<'_> {
    /// Do the objects of the class type `t` count atomically (module docs)?
    pub(in crate::lower) fn atomic_class(&mut self, t: TyId) -> bool {
        if self.jit || !self.executor_loaded() {
            return false;
        }
        let t = self.ph_rep(t);
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return false;
        };
        if !self.is_class(t) {
            return false;
        }
        let root = self.class_root(d);
        record::answer("atomic_class", root, |_| self.atomic_family(root))
    }

    /// Is `t` such a class that nothing extends: has a value of this type the fields of `t` and no
    /// others? Then what it holds is what the type's fields say.
    pub(in crate::lower) fn whole_object(&mut self, t: TyId) -> bool {
        match *self.raw_kind(t) {
            TyKind::Adt(d, _) => {
                self.is_class(t) && self.atomic_class(t) && !self.has_subclasses(d)
            }
            _ => false,
        }
    }

    /// The types of all that an object held as the class type `t`, which counts atomically, may hold:
    /// the fields of `t`, and those that the classes extending it declare.
    pub(in crate::lower) fn held_parts(&mut self, t: TyId) -> Vec<TyId> {
        let mut parts = self.fields_of(t).to_vec();
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return parts;
        };
        for c in self.subclasses(d) {
            if let hir::Def::Adt(a) = self.hir.def(c) {
                parts.extend(a.fields.iter().map(|f| f.ty));
            }
        }
        parts
    }

    /// Do the objects of the family whose root is `root` count atomically?
    fn atomic_family(&mut self, root: DefId) -> bool {
        if let Some(&known) = self.atomic_classes.get(&root) {
            return known;
        }
        // (A family that holds itself is not one: its answer while it is asked is no.)
        self.atomic_classes.insert(root, false);
        let mut family = vec![root];
        family.extend(self.subclasses(root));
        let constants = self.constant_classes();
        let held = family.iter().any(|c| constants.contains(c));
        let is = held && family.iter().all(|&c| self.class_counts_alone(c));
        self.atomic_classes.insert(root, is);
        is
    }

    /// The classes that module constants nothing assigns have as their types.
    fn constant_classes(&mut self) -> std::rc::Rc<FxHashSet<DefId>> {
        if let Some(all) = &self.constant_classes {
            return all.clone();
        }
        let hir = self.hir;
        let assigned = self.reassigned().clone();
        let found = record::table(|_| unassigned(hir, &assigned));
        let all: FxHashSet<DefId> = (found.into_iter())
            .filter_map(|t| match *self.raw_kind(t) {
                TyKind::Adt(d, _) if self.is_class(t) => Some(d),
                _ => None,
            })
            .collect();
        let all = std::rc::Rc::new(all);
        self.constant_classes = Some(all.clone());
        all
    }

    /// The class `d` as it is declared: its type with its own parameters.
    fn class_as_declared(&mut self, d: DefId, generics: u32) -> TyId {
        let own = (0..generics)
            .map(|i| self.intern(TyKind::Param(i)))
            .collect();
        self.intern(TyKind::Adt(d, own))
    }

    /// Is nothing about an object of class `d` but its count shared between threads that hold it?
    fn class_counts_alone(&mut self, d: DefId) -> bool {
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        if a.kind != AdtKind::Class || a.c_type || a.absent || a.dispose.is_some() {
            return false;
        }
        let t = self.class_as_declared(d, a.generics);
        let marked = self.tracked_class(t)
            || self.marked(Mark::Freezable, d)
            || self.lock_counted(t)
            || self.weak_capable(t)
            || self.slot_target(t)
            || self.is_extra_keys(t)
            || self.runs_traps(t);
        if marked {
            return false;
        }
        let by_name = self.written_by_name(t);
        let readonly = self.readonly_fields(d);
        (0u32..).zip(&a.fields).all(|(i, f)| {
            let fixed = f.name.starts_with('#') || !by_name || readonly.contains(&f.name);
            let quiet = fixed && !f.weak && !f.cell && !self.assigned_in_class(t, i);
            quiet && self.field_counts_alone(f.ty)
        })
    }

    /// Does some code assign field `index` of the class `base` itself outside its constructors, or a
    /// constructor once others may see the object? Not asked: a write by the field's name that reaches
    /// the object as another type, or through `any` (`Cx::written_by_name`), which a `#` or `readonly`
    /// field is safe from.
    fn assigned_in_class(&mut self, base: TyId, index: u32) -> bool {
        record::answer("assigned_in_class", (base, index), |_| {
            // (Asked for the table of the program's field writes it makes.)
            let _ = self.field_written(base, index);
            let (Some(writes), TyKind::Adt(d, _)) = (self.field_writes.clone(), self.kind(base))
            else {
                return true;
            };
            let Some((root, name)) = self.field_root(d, index) else {
                return true;
            };
            let (named, keyed) = writes.all.in_class(root, name);
            let unnamed = keyed && self.marked(Mark::Assigned, d);
            named || unnamed || self.written_late(base, index)
        })
    }

    /// The names of the `readonly` fields of `d`, which no write by name changes.
    fn readonly_fields(&self, d: DefId) -> Vec<String> {
        let members = self.hir.dyn_members();
        let of = members.as_ref().and_then(|m| m.get(&d));
        (of.into_iter().flatten())
            .filter(|m| m.kind == DynMemberKind::ReadonlyField)
            .map(|m| m.name.clone())
            .collect()
    }

    /// Has a field declared with type `t` no count, an atomic one, or is it a function? A type
    /// parameter may stand for anything: no.
    fn field_counts_alone(&mut self, t: TyId) -> bool {
        match *self.raw_kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Shared(_) => true,
            TyKind::Option(x, _) => self.field_counts_alone(x),
            TyKind::Adt(d, _) if self.is_class(t) => {
                let root = self.class_root(d);
                self.atomic_family(root)
            }
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Literal(_) => {
                true
            }
            _ => false,
        }
    }
}

/// The types of the slots nothing assigns.
fn unassigned(hir: Whole<'_>, assigned: &FxHashSet<DefId>) -> Vec<TyId> {
    let slots = hir.module_state().into_iter().flat_map(|m| &m.slots);
    slots
        .filter_map(|d| match hir.def(*d) {
            hir::Def::Global(g) if !g.weak && !assigned.contains(d) => Some(g.ty),
            _ => None,
        })
        .collect()
}
