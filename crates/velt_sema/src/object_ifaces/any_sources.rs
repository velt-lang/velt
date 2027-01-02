//! The object types whose values are converted to `any` (`crate::object_ifaces`), and whose code
//! converts them. std's unit has those all of std converts. A program may view an object of one of
//! them as a type of its own (`any as T`), so where only std's code that it doesn't have converts
//! one, it is no source of a view ([`Ctx::own_sources`]): a type of optional fields takes any
//! object, and one of std's options types made the program's casts views, which a whole-program
//! check has none of.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::units::Stage;

impl Ctx<'_> {
    /// A value of type `t` converted to `any` (module docs): the object types in it, also
    /// those of its fields, elements and options (`{ inner: { … } }`, whose `inner` an `any`
    /// may give), and a literal's own interface type.
    pub(crate) fn note_dyn_object_source(&mut self, t: TyId) {
        self.note_dyn_object_source_in(t, None);
    }

    /// A value of type `t` that the program's own code converts to `any`.
    pub(crate) fn note_own_source(&mut self, t: TyId) {
        self.object_impls.generic_sources |= self.has_type_params(t);
    }

    /// The types converted to `any` in generic code of the program's own, as each site that
    /// instantiates it makes them (`pass(o)` of `pass<T>(t: T) { return read(t); }`), are sources as
    /// those converted elsewhere (#8220). Asked where the program converts what an `any` holds to an
    /// object type or an interface alone (`to_iface`): no other looks at them.
    ///
    /// A program may hold hundreds of types so (what each `Signal<T>` is of), and cast to as many. So one
    /// held in no other way (`generic_only`) is viewed only where the cast would stop otherwise;
    /// elsewhere the cast copies it, as before (`Ctx::copied_as_before`).
    pub(super) fn note_generic_sources(&mut self, to_iface: bool) {
        let casts = to_iface || self.object_impls.views.casts_any();
        if !self.object_impls.generic_sources || !casts {
            return;
        }
        let before = self.view_sources();
        for t in crate::any_iface_sites::held_in_generics(self) {
            self.note_dyn_object_source(t);
        }
        let mut more: FxHashSet<TyId> = self.view_sources().into_iter().collect();
        before.iter().for_each(|t| _ = more.remove(t));
        self.object_impls.generic_only = more;
    }

    /// [`Self::note_dyn_object_source`] in the body of `by` (`None`: outside a function).
    pub(crate) fn note_dyn_object_source_in(&mut self, t: TyId, by: Option<DefId>) {
        let app = self.units_stage == Stage::App;
        if self.makes_unit() {
            self.unit_sums.any_types.entry(t).or_default().note(by);
        }
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            let new = self.object_impls.seen.insert(t);
            // One std's code converts too: the types in it are the program's own as well.
            if !(app && self.object_impls.own.insert(t)) && !new {
                continue;
            }
            if let Some(members) = self.union_members(t) {
                todo.extend(members);
                continue;
            }
            match self.ty.kind(t).clone() {
                // A type whose fields never end: the program is rejected
                // (`crate::expansive_types`). A deep type that is not one is walked to its end.
                TyKind::Adt(d, a) if self.grows_without_end(d, &a) => {
                    self.objects.expansive_cut = Some(d);
                }
                TyKind::Adt(d, a) if self.is_object_type(t) => {
                    // One with type arguments (made in a generic function) does not convert
                    // yet, but may be viewed; its fields may hold functions (`{ setup }`).
                    if !new {
                    } else if a.is_empty() {
                        self.object_impls.sources.push(t);
                    } else if !self.has_type_params(t) {
                        self.object_impls.views.classes.push(t);
                    }
                    let fields: Vec<TyId> = (self.adt(d).into_iter())
                        .flat_map(|x| x.fields.iter().map(|f| f.ty))
                        .collect();
                    for f in fields {
                        todo.push(match a.is_empty() {
                            true => f,
                            false => self.subst(f, &a),
                        });
                    }
                }
                TyKind::Dyn(..) if !new => {}
                TyKind::Dyn(i, _) if self.literal_ifaces.contains(&i) => {
                    self.object_impls.sources.push(t);
                }
                TyKind::Dyn(i, _) if !crate::any_iface_sites::std_def(self, i) => {
                    self.object_impls.views.ifaces.push(t);
                }
                TyKind::Adt(d, _)
                    if self.class_of(t).is_some()
                        && !self.has_type_params(t)
                        && !crate::any_iface_sites::std_def(self, d) =>
                {
                    if new {
                        self.object_impls.views.classes.push(t);
                    }
                }
                // What std's collections hold (`cache.get(k)` of an `any`, #5879).
                TyKind::Adt(d, a) if crate::any_iface_sites::std_def(self, d) => todo.extend(a),
                TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
                TyKind::Tuple(es) => todo.extend(es),
                TyKind::Map(k, v) => todo.extend([k, v]),
                // A function called through `any` converts each argument to its parameter's
                // type, as `x as T` does, and gives its result as an `any`.
                TyKind::FnPtr { params, ret, .. } => {
                    for p in params {
                        self.note_dyn_object_target(p);
                    }
                    todo.push(ret);
                }
                _ => {}
            }
        }
    }

    /// Of `sources`, a list std's unit starts, those a whole-program check would have: what the
    /// app's code converts to `any`, or std's code the program has.
    pub(crate) fn own_sources(&mut self, sources: &mut Vec<TyId>) {
        if self.units_stage != Stage::App {
            return;
        }
        crate::body::lazy_std::prepare_walk(self);
        let has = |d| crate::units::has_code(self, d);
        let mut reached: Vec<TyId> = (self.unit_sums.any_types.iter())
            .filter(|(t, users)| !self.object_impls.own.contains(t) && users.any(has))
            .map(|(t, _)| *t)
            .collect();
        reached.sort_unstable_by_key(|t| t.0);
        for t in reached {
            self.note_dyn_object_source_in(t, None);
        }
        let (impls, sums) = (&self.object_impls, &self.unit_sums);
        // One the app's check made (a widened type) was noted nowhere.
        sources.retain(|t| impls.own.contains(t) || !sums.any_seen.contains(t));
    }
}
