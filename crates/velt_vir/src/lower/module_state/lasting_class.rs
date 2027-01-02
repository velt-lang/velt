//! Classes whose objects may last: a module constant that holds one is read without the module lock
//! whatever the program does with the object: keeps it, boxes it into an `any`, compares it, uses it
//! as a key, sends it to another task.
//!
//! A constant that holds an object is read by several tasks, and what they take out of its slot is
//! another reference to the one object, whose count is plain: that is what the module lock was there
//! for. But nobody needs that count. The slot never changes, and neither do the fields of the object,
//! so all that is reached from it is there until the process ends. So when an initializer has filled the
//! slot, under the lock, the objects in it are marked (lasting_deep.rs): a count word with the mark
//! is never written again (rc_lasting.rs), and nothing that looks at it takes the object for the only
//! reference's.
//!
//! A reference is counted where only the type is known, which may be a base of the object's class. So
//! the classes of a *family*, a class without a base with every class that extends it, have that one
//! test of the mark in front of each count, and it is asked of the classes as they are declared, not of
//! the types a generic one is used with:
//!
//! - some constant nothing assigns has a class of the family as its type, or holds a function that
//!   captured such an object (captured.rs): other families count as ever;
//! - no class of it has a `dispose`;
//! - nothing else marks the count word of its objects or stands for them: they are no targets of weak
//!   references or keys of weak maps, not freezable, in no lock set, have no extra keys, and no proxy
//!   stands for them. (The cycle collector's number in the word goes when the mark comes: a marked object
//!   is in no set, and joins none.)
//! - their fields never change once the constructor is done: each is `#` or `readonly`, or the
//!   program writes no field by name; none is assigned outside constructors, or by a constructor
//!   after others may see the object; none is `weak` or kept out of line;
//! - each field's declared type has no count or an atomic one (a number, a boolean, a text, a
//!   `shared<T>`, `null`), is a class of such a family (also its own: a chain, a tree, a ring), is a
//!   function, which is asked to last with the object (lasting.rs), a list or an object type whose values
//!   nobody writes once they are made, or a union of these. One that names a type parameter may be: the walk
//!   knows what it is in each object.
//!
//! What the compiler can't see keeps the lock: another type in a field (an `any`, an interface, a map),
//! `velt dev`, a program without the executor, which has one thread and whose code stays as it is.

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, AdtKind, DefId, DynMemberKind, TyId, TyKind};

use crate::lower::record;
use crate::lower::std_defs::not_there::Mark;
use crate::lower::whole::Whole;
use crate::lower::Cx;

impl Cx<'_> {
    /// May the objects of the class type `t` last (module docs)?
    pub(in crate::lower) fn lasting_class(&mut self, t: TyId) -> bool {
        if self.jit || self.has_isolates() || !self.executor_loaded() {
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
        self.lasting_family(root)
    }

    /// [`Self::lasting_class`] of the classes whose root is `root`.
    pub(in crate::lower) fn lasting_family(&mut self, root: DefId) -> bool {
        record::answer("lasting_class", root, |_| self.clean_family(root))
    }

    /// May a counted value of type `t` last: an object of a class, a list, an object of an object type?
    pub(in crate::lower) fn may_be_lasting(&mut self, t: TyId) -> bool {
        self.lasting_class(t) || self.lasting_value(t)
    }

    /// May the lists, or the counted objects, of type `t` last: does a constant hold one, and does nobody write
    /// one once it is made?
    pub(in crate::lower) fn lasting_value(&mut self, t: TyId) -> bool {
        if self.jit || self.has_isolates() || !self.executor_loaded() {
            return false;
        }
        // In code that several types share, the one its questions are answered for (shape/).
        let t = self.ph_rep(t);
        let t = self.canon(t);
        if self.is_class(t) || !matches!(self.raw_kind(t), TyKind::Array(_) | TyKind::Adt(..)) {
            return false;
        }
        record::answer("lasting_value", t, |_| {
            let _ = self.held_families();
            self.constant_values.contains(&t)
        })
    }

    /// Does no code write a list of type `t` but into one it has just made?
    fn list_unwritten(&mut self, t: TyId) -> bool {
        // A list of a type parameter's values stands for lists of any type.
        let t = self.canon(t);
        !self.mentions_params(t) && self.stays_unwritten(t)
    }

    /// May a constant hold an object that lasts?
    pub(super) fn objects_last(&mut self) -> bool {
        !self.held_families().is_empty() || !self.constant_values.is_empty()
    }

    /// The classes of the family whose root is `root`.
    fn family(&mut self, root: DefId) -> Vec<DefId> {
        let mut family = vec![root];
        family.extend(self.subclasses(root));
        family
    }

    /// Is the family whose root is `root` clean (module docs), and may a module constant hold its
    /// objects?
    fn clean_family(&mut self, root: DefId) -> bool {
        self.held_families().contains(&root) && self.clean_as_written(root)
    }

    /// Is the family whose root is `root` clean, whoever holds its objects? Families that hold each
    /// other are asked together: one met again while it is asked counts as clean, and they are all
    /// clean or none is.
    fn clean_as_written(&mut self, root: DefId) -> bool {
        if let Some(&known) = self.clean_classes.get(&root) {
            return known;
        }
        let mut asked = vec![];
        let is = self.clean_in(root, &mut asked);
        match is {
            true => self
                .clean_classes
                .extend(asked.into_iter().map(|r| (r, true))),
            false => _ = self.clean_classes.insert(root, false),
        }
        is
    }

    /// The same while the families `asked` are asked too.
    fn clean_in(&mut self, root: DefId, asked: &mut Vec<DefId>) -> bool {
        if let Some(&known) = self.clean_classes.get(&root) {
            return known;
        }
        if asked.contains(&root) {
            return true;
        }
        asked.push(root);
        let family = self.family(root);
        // Each is asked, also after a no, for the next pass to have every answer.
        let mut all = true;
        for c in family {
            all &= self.class_stays(c, asked);
        }
        all
    }

    /// The roots of the families whose objects module constants nothing assigns may hold: the classes
    /// such constants have as their types, and those the fields of a clean one are declared with, and
    /// so on. What only an object that may change holds is reached with the lock, and stays plain.
    fn held_families(&mut self) -> std::rc::Rc<FxHashSet<DefId>> {
        if let Some(all) = &self.constant_classes {
            return all.clone();
        }
        let hir = self.hir;
        let assigned = self.reassigned().clone();
        let found = record::table(|_| unassigned(hir, &assigned));
        // (One that is only used in place is not counted as it is: used_in_place.rs.)
        let mut held: Vec<TyId> = vec![];
        for (d, t) in found {
            if !self.find_used_in_place(d) {
                held.push(t);
            }
        }
        held.extend(self.captured_by_constants(&assigned));
        let mut todo = vec![];
        self.constant_values.clear();
        for t in held {
            self.family_held(t, &mut todo, 0);
        }
        let mut all = FxHashSet::default();
        while let Some(root) = todo.pop() {
            if !all.insert(root) || !self.clean_as_written(root) {
                continue;
            }
            for c in self.family(root) {
                let hir::Def::Adt(a) = self.hir.def(c) else {
                    continue;
                };
                for f in &a.fields {
                    self.family_held(f.ty, &mut todo, 0);
                }
            }
        }
        // Of use are only those that may last.
        all.retain(|&root| self.clean_as_written(root));
        let all = std::rc::Rc::new(all);
        self.constant_classes = Some(all.clone());
        all
    }

    /// Adds to `all` the roots of the classes whose objects a value of type `t` is or holds in what lies in it,
    /// and notes the lists and counted objects in it that may last.
    fn family_held(&mut self, t: TyId, all: &mut Vec<DefId>, depth: u32) {
        // As deep as programs nest types; a generic class may hold ever larger ones.
        if depth > 12 {
            return;
        }
        let depth = depth + 1;
        let open = self.mentions_params(t);
        let parts = match *self.raw_kind(t) {
            TyKind::Option(x, _) => vec![x],
            TyKind::Adt(d, ref args) if self.is_class(t) => {
                let generic = !args.is_empty() && !open;
                all.push(self.class_root(d));
                // What the fields hold here; the declared types of all are asked with the family.
                match generic {
                    true => self.fields_of(t).to_vec(),
                    false => vec![],
                }
            }
            _ if open => vec![],
            TyKind::Array(e) => {
                let list = self.canon(t);
                match self.stays_as_written(t) && self.constant_values.insert(list) {
                    true => vec![e],
                    false => vec![],
                }
            }
            TyKind::Adt(d, _) => match self.hir.def(d) {
                hir::Def::Enum(e) => {
                    let n = e.variants.len() as u32;
                    (0..n).flat_map(|v| self.variant_tys(t, v)).collect()
                }
                _ => {
                    let object = self.canon(t);
                    match self.value_parts(t) {
                        Some(parts) => parts,
                        None if self.stays_as_written(t) && self.constant_values.insert(object) => {
                            self.fields_of(t).to_vec()
                        }
                        None => vec![],
                    }
                }
            },
            _ => vec![],
        };
        for p in parts {
            self.family_held(p, all, depth);
        }
    }

    /// Is `t` a union whose members may last, with one that has a count among them?
    pub(super) fn union_may_last(&mut self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return false;
        };
        matches!(self.hir.def(d), hir::Def::Enum(_))
            && !self.counts_atomically(t, 0)
            && self.stays_as_written(t)
    }

    /// The class `d` as it is declared: its type with its own parameters.
    fn class_as_declared(&mut self, d: DefId, generics: u32) -> TyId {
        let own = (0..generics)
            .map(|i| self.intern(TyKind::Param(i)))
            .collect();
        self.intern(TyKind::Adt(d, own))
    }

    /// Does an object of class `d` stay as its constructor left it, with nothing beside its fields that
    /// threads which hold it would share?
    fn class_stays(&mut self, d: DefId, asked: &mut Vec<DefId>) -> bool {
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        if a.kind != AdtKind::Class || a.c_type || a.absent || a.dispose.is_some() {
            return false;
        }
        let t = self.class_as_declared(d, a.generics);
        let marked = self.marked(Mark::Freezable, d)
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
        (0u32..).zip(&a.fields).fold(true, |all, (i, f)| {
            let fixed = f.name.starts_with('#') || !by_name || readonly.contains(&f.name);
            let quiet = fixed && !f.weak && !f.cell && !self.assigned_in_class(t, i);
            quiet && self.field_stays(f.ty, asked) && all
        })
    }

    /// Does some code assign field `index` of the class `base` itself outside its constructors, or a
    /// constructor once others may see the object? Not asked: a write by the field's name that reaches
    /// the object as another type, or through `any` (`Cx::written_by_name`), which a `#` or `readonly`
    /// field is safe from.
    pub(in crate::lower) fn assigned_in_class(&mut self, base: TyId, index: u32) -> bool {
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

    /// [`Self::field_stays`] of a value that is no field of such a class.
    pub(super) fn stays_as_written(&mut self, t: TyId) -> bool {
        self.field_stays(t, &mut vec![])
    }

    /// May what a field declared with type `t` holds last (module docs)?
    fn field_stays(&mut self, t: TyId, asked: &mut Vec<DefId>) -> bool {
        match *self.raw_kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Shared(_) | TyKind::Param(_) => {
                true
            }
            TyKind::Option(x, _) => self.field_stays(x, asked),
            TyKind::Adt(d, _) if self.is_class(t) => {
                let root = self.class_root(d);
                self.clean_in(root, asked)
            }
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Literal(_) => {
                true
            }
            TyKind::Array(_) | TyKind::Adt(..) if self.mentions_params(t) => true,
            TyKind::Array(e) => self.once((t, asked), |cx, asked| {
                let unwritten = cx.list_unwritten(t);
                cx.field_stays(e, asked) && unwritten
            }),
            TyKind::Adt(d, _) => self.once((t, asked), |cx, asked| {
                if let hir::Def::Enum(e) = cx.hir.def(d) {
                    let n = e.variants.len() as u32;
                    let parts: Vec<TyId> = (0..n).flat_map(|v| cx.variant_tys(t, v)).collect();
                    return cx.all_stay(parts, asked);
                }
                if let Some(parts) = cx.value_parts(t) {
                    return cx.all_stay(parts, asked);
                }
                let unwritten = cx.boxed(t) && cx.object_unwritten(t);
                let parts = cx.fields_of(t).to_vec();
                cx.all_stay(parts, asked) && unwritten
            }),
            _ => false,
        }
    }

    /// [`Self::field_stays`] of each of `parts`. All are asked, so that one more pass has the answer to all
    /// (boxing/lists.rs `stays_unwritten`).
    fn all_stay(&mut self, parts: Vec<TyId>, asked: &mut Vec<DefId>) -> bool {
        let mut all = true;
        for p in parts {
            all &= self.field_stays(p, asked);
        }
        all
    }

    /// `ask` of type `t`, whose values may hold others of the type: one met again while it is asked says yes, as
    /// [`Self::clean_in`] does.
    fn once(
        &mut self,
        (t, asked): (TyId, &mut Vec<DefId>),
        ask: impl FnOnce(&mut Self, &mut Vec<DefId>) -> bool,
    ) -> bool {
        if self.values_asked.contains(&t) {
            return true;
        }
        self.values_asked.push(t);
        let is = ask(self, asked);
        self.values_asked.pop();
        is
    }
}

/// The slots nothing assigns, with their types.
fn unassigned(hir: Whole<'_>, assigned: &FxHashSet<DefId>) -> Vec<(DefId, TyId)> {
    let slots = hir.module_state().into_iter().flat_map(|m| &m.slots);
    slots
        .filter_map(|d| match hir.def(*d) {
            hir::Def::Global(g) if !g.weak && !assigned.contains(d) => Some((*d, g.ty)),
            _ => None,
        })
        .collect()
}
