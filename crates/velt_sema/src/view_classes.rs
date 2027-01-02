//! The objects a view's type may be a view of besides plain objects (`view_refusal.rs`): a class
//! instance, through its fields and accessors, and an object literal with accessors, through the
//! hidden struct that makes it.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::{is_setter_key, key_member_name};
use crate::hir::{AdtKind, DefId, TyId, TyKind};

impl Ctx<'_> {
    /// The object types a function held as an `any` may be seen as, each with a function type that stands for
    /// every function (velt_vir any_view/walk.rs `for_view_sources`): its properties are the ones written
    /// through an `any`, which a copy would not follow (#7529). So only those of `casts`, and of what is given
    /// without a cast, with a field of a name that is written so.
    pub(crate) fn function_pairs(&mut self, casts: &[TyId]) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        let written: FxHashSet<String> = (views.writes.iter())
            .filter(|w| w.2)
            .map(|w| w.1.clone())
            .collect();
        if written.is_empty() {
            return vec![];
        }
        let given = views.given.iter().map(|g| g.0);
        let mut to: Vec<TyId> = casts.iter().copied().chain(given).collect();
        to.sort_unstable();
        to.dedup();
        to.retain(|&t| {
            self.view_object(t)
                && !self.declared_by_std(t)
                && (self.view_fields(t)).is_some_and(|fs| fs.iter().any(|f| written.contains(&f.0)))
        });
        if to.is_empty() || !self.holds_functions() {
            return vec![];
        }
        let any_function = TyKind::FnPtr {
            params: vec![],
            ret: self.ty.unit,
            throws: self.ty.never,
            rest: false,
        };
        let f = self.ty.intern(any_function);
        to.into_iter().map(|t| (f, t)).collect()
    }

    /// Does the program convert a function to an `any`?
    fn holds_functions(&mut self) -> bool {
        let held = crate::any_iface_sites::held_types(self);
        (held.into_iter())
            .any(|t| matches!(self.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)))
    }

    /// The types of the objects converted to `any`: those noted, with the classes that inherit
    /// from a class noted (its object may be of one, #5492), a literal with accessors as the
    /// type of its object ([`Self::literal_object`]), also where its function is instantiated, and
    /// the objects an interface's value may be ([`Self::iface_objects`]).
    pub(crate) fn view_sources(&mut self) -> Vec<TyId> {
        crate::check_work::add_source_list();
        let mut sources = self.object_impls.sources.clone();
        sources.extend(self.object_impls.views.classes.iter().copied());
        self.own_sources(&mut sources);
        sources.extend(self.noted_subclasses());
        let rows = self.rows_held();
        sources.extend(rows);
        let mut seen = FxHashSet::default();
        sources.retain(|&t| seen.insert(t));
        let literal = |cx: &Self, t: TyId| matches!(cx.ty.kind(t), TyKind::Dyn(..));
        if sources
            .iter()
            .any(|&t| literal(self, t) && self.has_type_params(t))
        {
            let held = crate::any_iface_sites::held_types(self);
            let held = held.into_iter().filter(|&t| literal(self, t));
            sources.extend(held.filter(|t| !sources.contains(t)).collect::<Vec<_>>());
        }
        let mut out: Vec<TyId> = (sources.into_iter())
            .filter_map(|t| match literal(self, t) {
                true => self.literal_object(t),
                false => Some(t),
            })
            .collect();
        for t in self.iface_objects() {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// The object types (an object literal's hidden struct among them) and the program's classes that
    /// implement an interface whose values are converted to `any`, or one that extends it, with the
    /// classes that extend those: `ctx as unknown as Marked` of a `ctx: Ctx` views the object `ctx` is.
    fn iface_objects(&mut self) -> Vec<TyId> {
        let mut ifaces = self.object_impls.views.ifaces.clone();
        self.own_sources(&mut ifaces);
        let ifaces: FxHashSet<DefId> = (ifaces.into_iter())
            .filter_map(|t| match self.ty.kind(t) {
                TyKind::Dyn(i, _) => Some(*i),
                _ => None,
            })
            .collect();
        if ifaces.is_empty() {
            return vec![];
        }
        let mut out: Vec<TyId> = vec![];
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        // Of a generic class, the instantiations the program makes.
        let mut generic: FxHashSet<DefId> = FxHashSet::default();
        for m in self.impls.iter().filter(|m| self.loads_impl(m)) {
            let object =
                |t: TyId| self.literal_struct(t) || self.is_object_type(t) || self.view_class(t);
            let class = || self.class_of(m.ty).filter(|_| !self.declared_by_std(m.ty));
            let known = match m.generics {
                0 => object(m.ty),
                _ => class().is_some(),
            };
            let met = || (ifaces.iter()).any(|&i| self.extends_or_is_iface(m.iface, i, 0));
            if seen.contains(&m.ty) || !known || !met() {
                continue;
            }
            seen.insert(m.ty);
            match class().filter(|_| m.generics != 0) {
                Some((d, _)) => _ = generic.insert(d),
                None => out.push(m.ty),
            }
        }
        let classes: Vec<DefId> = (out.iter())
            .filter_map(|&t| self.class_of(t).map(|c| c.0))
            .chain(generic.iter().copied())
            .collect();
        if classes.is_empty() {
            return out;
        }
        // The classes that extend each, found in one walk.
        let below = crate::ownership::subclass_map(self);
        for &d in classes.iter().filter_map(|d| below.get(d)).flatten() {
            let plain = self.adt(d).is_some_and(|a| a.generics.names.is_empty());
            let t = self.ty.intern(TyKind::Adt(d, vec![]));
            if !plain {
                generic.insert(d);
            } else if seen.insert(t) {
                out.push(t);
            }
        }
        out.extend(crate::any_iface_sites::made_instances(self, &generic));
        out
    }

    /// The type a cast's value of static type `t` tells its object by: an object type, an interface
    /// of the program's or the type of a literal; `None` where the object may be of any type.
    pub(crate) fn cast_source(&mut self, t: TyId) -> Option<TyId> {
        let t = self.present(t);
        if self.dynamic(t).is_some() || self.has_type_params(t) || self.union_members(t).is_some() {
            return None;
        }
        match self.ty.kind(t) {
            TyKind::Dyn(..) => Some(t),
            TyKind::Adt(..) if self.is_object_type(t) => Some(t),
            _ => None,
        }
    }

    /// May a cast the program makes to object type `t` be of an object of type `s`
    /// (`Views::casts_from`)? `made`: the types of the objects of each interface, once asked.
    pub(crate) fn cast_makes(
        &mut self,
        s: TyId,
        from: &[Option<TyId>],
        made: &mut FxHashMap<TyId, FxHashSet<TyId>>,
    ) -> bool {
        if from.is_empty() {
            return true;
        }
        for &f in from {
            let Some(f) = f else { return true };
            if f == s || self.one_type(f, s) {
                return true;
            }
            if !matches!(self.ty.kind(f), TyKind::Dyn(..)) {
                continue;
            }
            // An instance of a generic class is of the one that implements the interface.
            let generic = self.at_own_params(s);
            let types = self.objects_of(f, made);
            if types.contains(&s) || generic.is_some_and(|g| types.contains(&g)) {
                return true;
            }
        }
        false
    }

    /// The class of the instance type `t` at its own type parameters (`Box<T>` of a `Box<number>`).
    pub(crate) fn at_own_params(&mut self, t: TyId) -> Option<TyId> {
        let (d, args) = self.class_of(t).filter(|c| !c.1.is_empty())?;
        let own = (0..args.len() as u32).map(|i| self.ty.param(i)).collect();
        Some(self.ty.intern(TyKind::Adt(d, own)))
    }

    /// The types of the objects a value of interface type `f` may be. `made`: those of each, once asked.
    pub(crate) fn objects_of<'m>(
        &mut self,
        f: TyId,
        made: &'m mut FxHashMap<TyId, FxHashSet<TyId>>,
    ) -> &'m FxHashSet<TyId> {
        made.entry(f).or_insert_with(|| {
            let TyKind::Dyn(i, _) = *self.ty.kind(f) else {
                return FxHashSet::default();
            };
            let mut types: FxHashSet<TyId> = (self.impls.iter())
                .filter(|m| self.extends_or_is_iface(m.iface, i, 0) && self.loads_impl(m))
                .map(|m| m.ty)
                .collect();
            types.extend(self.literal_object(f));
            types
        })
    }

    /// Is object type `t` (or the core of an optional one) an interface or a class of std? An
    /// anonymous one isn't: its definition is the first of its shape, std's or the program's.
    pub(crate) fn declared_by_std(&self, t: TyId) -> bool {
        match self.ty.kind(self.present(t)) {
            TyKind::Adt(d, _) => {
                std_def(self, *d) && self.adt(*d).is_some_and(|a| a.kind != AdtKind::Anon)
            }
            _ => false,
        }
    }

    /// The program's classes that inherit from one converted to `any`: a generic one as each
    /// instantiation the program makes (#5504).
    fn noted_subclasses(&mut self) -> Vec<TyId> {
        let noted = self.object_impls.views.classes.clone();
        if noted.is_empty() {
            return vec![];
        }
        let heads: FxHashSet<DefId> = (noted.iter())
            .filter_map(|&t| self.class_of(t).map(|c| c.0))
            .collect();
        let (mut found, mut generic) = (vec![], FxHashSet::default());
        for d in (0..self.info.len() as u32).map(DefId) {
            let Some(a) = self.adt(d).filter(|a| a.base.is_some()) else {
                continue;
            };
            let params = a.generics.len() as u32;
            if params == 0 {
                found.push(self.ty.intern(TyKind::Adt(d, vec![])));
                continue;
            }
            let own = (0..params)
                .map(|k| self.ty.intern(TyKind::Param(k)))
                .collect();
            let t = self.ty.intern(TyKind::Adt(d, own));
            let bases = self.class_chain(t).split_off(1);
            if (bases.iter()).any(|&b| self.class_of(b).is_some_and(|c| heads.contains(&c.0))) {
                generic.insert(d);
            }
        }
        found.extend(crate::any_iface_sites::made_instances(self, &generic));
        found.retain(|&t| {
            !noted.contains(&t) && self.class_chain(t).iter().any(|b| noted.contains(b))
        });
        found
    }

    /// The type of the object an `any` made of a `t` holds, where `t` is the own interface of
    /// an object literal with accessors (`body::expr::literal_iface`): the hidden struct of the
    /// one literal that makes such values.
    pub(crate) fn literal_object(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::Dyn(i, args) = self.ty.kind(t).clone() else {
            return None;
        };
        if !self.literal_ifaces.contains(&i) || self.has_type_params(t) {
            return None;
        }
        let mut made: Vec<DefId> = (self.literal_structs.iter().copied())
            .filter(|&d| {
                self.adt(d)
                    .is_some_and(|a| a.implements.iter().any(|b| b.iface == i))
            })
            .collect();
        made.sort_unstable_by_key(|d| d.0);
        let [d] = made.as_slice() else {
            return None;
        };
        let a = self.adt(*d)?;
        let bound = a.implements.iter().find(|b| b.iface == i)?;
        // The struct's type parameters, as the interface's arguments name them.
        let own: Option<Vec<TyId>> = (0..a.generics.names.len() as u32)
            .map(|k| {
                let at = |b: &TyId| matches!(self.ty.kind(*b), TyKind::Param(p) if *p == k);
                args.get(bound.args.iter().position(at)?).copied()
            })
            .collect();
        Some(self.ty.intern(TyKind::Adt(*d, own?)))
    }

    /// Is `t` the hidden struct of an object literal with accessors?
    pub(crate) fn literal_struct(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _) if self.literal_structs.contains(d))
            && !self.has_type_params(t)
    }

    /// Is `t` a class of the program's, whose instances an object type may be a view of?
    pub(crate) fn view_class(&self, t: TyId) -> bool {
        self.object_class(t) && !self.declared_by_std(t)
    }

    /// Likewise, or one of std's, which is seen so for a field alone that the program adds
    /// (`Ctx::std_refused`). Not a record, whose keys are seen as fields in ways of their own
    /// (`Ctx::view_record`).
    pub(crate) fn object_class(&self, t: TyId) -> bool {
        self.class_of(t).is_some() && self.record_type_args(t).is_none() && !self.has_type_params(t)
    }

    /// The classes from `t` to its last base.
    pub(crate) fn class_chain(&mut self, t: TyId) -> Vec<TyId> {
        let mut out = vec![t];
        while let Some(base) = self.base_of(out[out.len() - 1]) {
            if out.contains(&base) {
                break;
            }
            out.push(base);
        }
        out
    }

    /// The accessors and methods of class `t` that another class of its chain does not hide:
    /// each member's name, and the types of its getter and of its setter's parameter.
    pub(crate) fn class_members(&mut self, t: TyId) -> Vec<(String, Option<TyId>, Option<TyId>)> {
        let mut out: Vec<(String, Option<TyId>, Option<TyId>)> = vec![];
        for c in self.class_chain(t) {
            let Some((d, args)) = self.class_of(c) else {
                break;
            };
            let Some(a) = self.adt(d) else { break };
            let mut own: Vec<(String, DefId)> = (a.methods.iter())
                .filter(|(_, m)| !m.is_static)
                .map(|(k, m)| (k.clone(), m.def))
                .collect();
            own.sort();
            let mut here: Vec<(String, Option<TyId>, Option<TyId>)> = vec![];
            for (key, def) in own {
                let name = key_member_name(&key).to_string();
                let f = self.fn_info(def);
                let (get, set) = match (is_setter_key(&key), f.is_getter) {
                    (true, _) => (None, f.params.last().map(|p| p.ty)),
                    (false, true) => (Some(f.ret), None),
                    (false, false) => (None, None),
                };
                let mut put = |t: Option<TyId>| t.map(|t| self.subst(t, &args));
                let (get, set) = (put(get), put(set));
                match here.iter_mut().find(|m| m.0 == name) {
                    Some(m) => (m.1, m.2) = (m.1.or(get), m.2.or(set)),
                    None => here.push((name, get, set)),
                }
            }
            here.retain(|m| !out.iter().any(|o| o.0 == m.0));
            out.extend(here);
        }
        out
    }

    /// The properties of class `t`, as [`Self::view_fields`] gives an object type's: its fields
    /// and accessors, a method or any other member as a `never`.
    pub(crate) fn class_fields(&mut self, t: TyId) -> Vec<(String, TyId, bool)> {
        let mut out: Vec<(String, TyId, bool)> = vec![];
        if let Some((d, args)) = self.class_of(t) {
            let fields: Vec<_> = (self.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| (f.name.clone(), f.ty, f.optional)))
                .collect();
            out.extend(
                fields
                    .into_iter()
                    .map(|(n, f, o)| (n, self.subst(f, &args), o)),
            );
        }
        for (name, get, set) in self.class_members(t) {
            if out.iter().any(|f| f.0 == name) {
                continue;
            }
            let ty = match (get, set) {
                (Some(g), Some(s)) if !self.one_type(g, s) => self.ty.never,
                (Some(g), _) => g,
                (None, _) => self.ty.never,
            };
            out.push((name, ty, false));
        }
        out
    }

    /// Is `name` a getter without a setter of class `t`, or of the literal with accessors that
    /// makes objects of type `t`? A write to it is a `TypeError`.
    pub(crate) fn getter_alone(&mut self, t: TyId, name: &str) -> bool {
        self.accessors_of(t, name) == (true, false)
    }

    /// Is `name` a getter of class `t`, or of the literal with accessors whose hidden struct is `t`?
    pub(crate) fn has_getter(&mut self, t: TyId, name: &str) -> bool {
        self.accessors_of(t, name).0
    }

    /// Has it a getter `name`, and a setter?
    fn accessors_of(&mut self, t: TyId, name: &str) -> (bool, bool) {
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return (false, false);
        };
        let d = *d;
        // A literal's accessors are functions in its fields: asked for those first, as it may be a
        // class too (one whose methods use `this`).
        if !self.literal_structs.contains(&d) {
            let field = |a: &crate::defs::AdtInfo| a.fields.iter().any(|f| f.name == name);
            if !self.object_class(t) || self.adt(d).is_some_and(field) {
                return (false, false);
            }
            let members = self.class_members(t);
            let own = members.iter().find(|m| m.0 == name);
            return own.map_or((false, false), |m| (m.1.is_some(), m.2.is_some()));
        }
        let iface = (self.adt(d))
            .and_then(|a| a.implements.first())
            .and_then(|b| self.iface(b.iface));
        iface.map_or((false, false), |i| {
            let has = |setter: bool| {
                (i.methods.iter()).any(|m| match m.name.strip_prefix("set ") {
                    Some(n) => setter && n == name,
                    None => !setter && m.is_getter && m.name == name,
                })
            };
            (has(false), has(true))
        })
    }

    /// May the getter or the setter `name` of class `t` (or of its bases), or of the literal with
    /// accessors whose hidden struct is `t`, throw? A view reads and writes through `any`, whose
    /// accessor calls end the process on an error a `catch` would take.
    /// With one error type for all, what such a call throws reaches the `catch` (velt_vir
    /// lower/any_threw.rs `getter_catches`).
    pub(crate) fn accessor_throws(&mut self, t: TyId, name: &str) -> bool {
        if self.ty.table.one_error.is_some() {
            return false;
        }
        if self.literal_struct(t) {
            // A literal's accessors are functions in its fields `name` and `set name`.
            let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
                return false;
            };
            let setter = format!("set {name}");
            let held: Vec<TyId> = (self.adt(d).into_iter())
                .flat_map(|a| a.fields.iter())
                .filter(|f| f.name == name || f.name == setter)
                .map(|f| f.ty)
                .collect();
            let held: Vec<TyId> = held.into_iter().map(|f| self.subst(f, &args)).collect();
            return held.into_iter().any(|f| match *self.ty.kind(f) {
                TyKind::FnPtr { throws, .. } => self.may_throw(throws),
                TyKind::Closure(c) => self.accessor_fn_throws(c),
                _ => false,
            });
        }
        let chain = match self.object_class(t) {
            true => self.class_chain(t),
            false => return false,
        };
        for c in chain {
            let Some(d) = (match self.ty.kind(c) {
                TyKind::Adt(d, _) => Some(*d),
                _ => None,
            }) else {
                break;
            };
            let Some(a) = self.adt(d) else { break };
            let defs: Vec<DefId> = (a.methods.iter())
                .filter(|(k, m)| !m.is_static && key_member_name(k) == name)
                .map(|(_, m)| m.def)
                .collect();
            let field = a.fields.iter().any(|f| f.name == name);
            for &f in &defs {
                if self.accessor_fn_throws(f) {
                    return true;
                }
            }
            if !defs.is_empty() || field {
                return false;
            }
        }
        false
    }

    /// May `f`, an accessor, throw? Before the throws of the program's functions are inferred
    /// (`view_refusal/early.rs`), by what its body and those it calls throw as they were checked.
    fn accessor_fn_throws(&mut self, f: DefId) -> bool {
        if !self.views_early.asking() {
            return self.fn_throws(f).is_some_and(|e| self.may_throw(e));
        }
        if let Some(may) = self.views_early.throws(f) {
            return may;
        }
        crate::check_work::add_early_accessor();
        let throws = crate::throws::throws_now(self, f, &[]);
        let may = throws.is_some_and(|e| self.may_throw(e));
        self.views_early.note_throws(f, may);
        may
    }

    /// Is `e`, an error type, one that may hold an error? Not `never`, nor the error set of a
    /// function type written without `throws` (`TyOp::ErrSite`) nothing is known to throw into.
    fn may_throw(&mut self, e: TyId) -> bool {
        !self.no_errors(e) && !self.var_known_empty(e)
    }

    /// Is `name` a `readonly` field of class `t` or of one of its bases? Node writes it through a
    /// type without `readonly`, where nothing writes it through `any` yet.
    pub(crate) fn readonly_field(&mut self, t: TyId, name: &str) -> bool {
        if !self.object_class(t) {
            return false;
        }
        for c in self.class_chain(t) {
            let Some((d, _)) = self.class_of(c) else {
                break;
            };
            let Some(a) = self.adt(d) else { break };
            if let Some(f) = a.fields.iter().find(|f| f.name == name) {
                return f.readonly;
            }
        }
        false
    }

    /// The properties of the literal with accessors whose hidden struct is `d<args>`, as
    /// [`Self::view_fields`] gives an object type's: its fields, and its getters by what they
    /// return. A property no field stands for (a method, a setter alone, or one that takes another
    /// type than the getter returns) is a `never`, which fits nothing.
    pub(crate) fn literal_fields(
        &mut self,
        d: DefId,
        args: &[TyId],
    ) -> Option<Vec<(String, TyId, bool)>> {
        let bound = self.adt(d)?.implements.first()?.clone();
        let i = self.iface(bound.iface)?;
        let mut out: Vec<(String, TyId, bool)> = (i.fields.iter())
            .map(|f| (f.name.clone(), f.ty, f.optional))
            .collect();
        let mut setters = vec![];
        for m in &i.methods {
            match m.name.strip_prefix("set ") {
                Some(n) => setters.push((n.to_string(), m.params.first().map(|p| p.ty))),
                None if m.is_getter => out.push((m.name.clone(), m.ret, false)),
                None => out.push((m.name.clone(), self.ty.never, false)),
            }
        }
        for (name, takes) in setters {
            let same = (out.iter().position(|f| f.0 == name))
                .filter(|&k| takes.is_some_and(|t| self.one_type(t, out[k].1)));
            if same.is_none() {
                out.retain(|f| f.0 != name);
                out.push((name, self.ty.never, false));
            }
        }
        let iargs: Vec<TyId> = (bound.args.iter()).map(|&a| self.subst(a, args)).collect();
        for f in &mut out {
            f.1 = self.subst(f.1, &iargs);
        }
        Some(out)
    }
}
