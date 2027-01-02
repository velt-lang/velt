//! The methods a call through an interface, a virtual method or a type parameter's method may
//! run, for [`super::changes`] (#854): the class's own method and its subclasses' overrides, or
//! the implementations of that interface method. An object type implements an interface with
//! the functions its literals store in the field of the method's name (`{ render(c) { … } }`,
//! sema's `Plugin literal` types, `object_ifaces.rs`): those are followed when every literal of the type stores a closure or a
//! named function there. When the set of methods is not known completely here (a literal
//! storing another value, a spread making the object, an implementation of another kind, an
//! `any` converted to the interface), there
//! are no targets and the caller stays conservative.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, PassMode, TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};
use crate::ownership::patch::implementation_modes;

use super::values::{fits, ValueIndex};

/// A method a call may run, and how many of the call's arguments it does not take first (1
/// for a literal's function, which takes no `this`).
pub(in crate::ownership) type Target = (DefId, usize);

/// [`method_targets`] found so far, per kind of call, interface or class, and slot.
type TargetCache = FxHashMap<(u8, u32, u32), Option<Vec<Target>>>;

/// [`value_targets`] found so far.
type ValueCache = FxHashMap<(Vec<TyId>, Read), Option<Vec<Target>>>;

/// [`targets_by_name`] found so far, and the methods of the program and its packages, both per
/// method name.
#[derive(Default)]
pub(in crate::ownership) struct ByName {
    found: std::cell::RefCell<FxHashMap<String, Option<Vec<Target>>>>,
    methods: std::cell::OnceCell<FxHashMap<String, Vec<DefId>>>,
}

/// How a function value is read, which says what a call through it may run
/// ([`value_targets`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Read {
    /// From a place of a function type: the values made as that type.
    Typed,
    /// Of a type that is not a function type: the values that accept the arguments.
    Untyped,
    /// From an `any`: the values and bound methods that accept the arguments, whatever their
    /// number, since such a call passes what it is given.
    FromAny,
}

/// The functions the literals of each object type store in each field: `None` when one stores
/// a value that is not a closure or a named function, or a spread makes such an object.
#[derive(Default)]
pub(in crate::ownership) struct Literals {
    pub(super) fields: FxHashMap<(DefId, u32), Option<Vec<DefId>>>,
    /// The same of the class sema makes for a literal with methods of its own
    /// (`{ n: 0, bump() { this.n += 1; } }`), for `spawned::own_method`.
    pub(super) methods: FxHashMap<(DefId, u32), Option<Vec<DefId>>>,
    /// Object types a spread makes: their fields hold what was copied.
    pub(super) spread: Vec<DefId>,
    /// Interfaces the program converts an `any` to: what it holds may implement them in ways
    /// not listed here.
    pub(super) from_any: Vec<DefId>,
    /// The function values the program makes (closures, named functions used as values).
    values: Vec<DefId>,
    /// Each function value with the type it is made as: a function value converted to another
    /// function type is a new value, an adapter, made as that type.
    made: Vec<(DefId, TyId)>,
    /// The types the program converts to a dynamic value (`any`, `unknown`, `object`,
    /// `Function`): a function read from one may be one of their methods.
    pub(super) to_any: Vec<TyId>,
    /// A host or native extern may hand the program a function, an `any` or an interface value
    /// made outside it.
    outside: bool,
    /// The program or a package stores through an `any` somewhere (`o[k] = v`, `self.out = v`):
    /// without one, nothing is fed by key (keyed.rs).
    stores_by_key: bool,
    /// [`method_targets`] per kind of call (0 bound, 1 interface, 2 virtual), the interface or
    /// class, and the slot: a virtual call's are found by a walk over every class.
    targets: std::cell::RefCell<TargetCache>,
    /// Each class's direct subclasses.
    subclasses: FxHashMap<DefId, Vec<DefId>>,
    /// [`value_targets`] per call shape (the parameters wanted, read from an `any`, operands in
    /// front), so that each is found once, not at every call of that shape.
    by_shape: std::cell::RefCell<ValueCache>,
    /// The function values by the first parameter that is not open.
    index: ValueIndex,
    /// The same, by the type each is made as, for a call through a place of a function type.
    made_as: ValueIndex,
    /// [`held_adts`], found once.
    held: std::cell::RefCell<Option<Vec<DefId>>>,
    /// The program's and packages' calls, for keyed.rs: (caller, callee) for a direct call, a
    /// constructor and a closure made; a dispatched call with its receiver's type; the
    /// functions that call through a function value or one read from an `any`; and those that
    /// store through an `any`.
    pub(super) calls: Vec<(DefId, DefId)>,
    pub(super) dispatch: Vec<(DefId, Callee, Option<TyId>)>,
    pub(super) through_values: Vec<DefId>,
    pub(super) through_any: Vec<DefId>,
    pub(super) store_sites: Vec<DefId>,
    /// The function whose body makes each closure, of the unit being checked.
    pub(super) made_in: FxHashMap<DefId, DefId>,
}

impl Literals {
    /// Field `k` of object type `d`, or of a literal's own class, gets `v`: a closure or a named
    /// function is followed, any other value makes the field's functions unknown.
    fn store(&mut self, cx: &Ctx, d: DefId, k: u32, v: &Expr) {
        let fields = match cx.adt(d) {
            Some(a) if object_type(a) => &mut self.fields,
            Some(a) if a.kind == AdtKind::Class && a.decl.get().is_none() => &mut self.methods,
            _ => return,
        };
        let f = match v.kind {
            E::Closure(c) => Some(c),
            E::FnRef(g, _) => Some(g),
            _ => None,
        };
        let entry = fields.entry((d, k)).or_insert_with(|| Some(vec![]));
        match (entry.as_mut(), f) {
            (Some(list), Some(g)) => list.push(g),
            _ => *entry = None,
        }
    }

    /// Scan the program's bodies (before any is taken out of `cx.defs`).
    pub(in crate::ownership) fn scan(cx: &Ctx) -> Literals {
        let mut out = Literals::default();
        // In a check by units, std's code the program has (`lazy_std::walks`), asked before a
        // definition is read (reading decodes it).
        for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
            velt_common::give_up::point();
            out.scan_def(cx, DefId(i as u32));
        }
        out.scan_initializers(cx);
        out.index = ValueIndex::of_values(cx, &out.values);
        out.made_as = ValueIndex::of_types(cx, &out.made);
        // The classes, from sema's information: `cx.defs` holds no ADT yet at this point. Those
        // of the modules the program has (`lazy_std::defs_of`: by units, std's unit holds every
        // module, and reading a definition decodes it).
        for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
            let crate::defs::DefInfo::Adt(a) = &cx.info[i] else {
                continue;
            };
            if let Some(TyKind::Adt(b, _)) = a.base.map(|b| cx.ty.kind(b).clone()) {
                out.subclasses.entry(b).or_default().push(DefId(i as u32));
            }
        }
        out
    }

    /// Scan the code of `def`, a function or a variable of a module.
    pub(super) fn scan_def(&mut self, cx: &Ctx, def: DefId) {
        let out = self;
        let i = def.0 as usize;
        let d = &cx.defs[i];
        // Function values std makes reach the program only through std's API; they come
        // with its declared effects (step 2), not with this join.
        let std = match cx.try_fn(def) {
            Some(info) => cx.scopes[info.module].is_std,
            None => cx.global(def).is_some_and(|g| cx.scopes[g.module].is_std),
        };
        match d {
            Some(Def::Fn(f)) => {
                let me = (!std).then_some(def);
                let of = cx.of_unit(def).then_some(def);
                walk::block(&f.body.block, &mut Scan(cx, out, std, me, of));
            }
            Some(Def::Global(g)) => walk::expr(&g.init, &mut Scan(cx, out, std, None, None)),
            // A module constant's initializer is kept with its info until the end.
            _ => {
                if let Some(init) = cx.global(def).and_then(|g| g.init.as_ref()) {
                    walk::expr(init, &mut Scan(cx, out, std, None, None));
                }
                if let Some(Def::ExternFn(x)) = d {
                    out.outside |= from_outside(cx, DefId(i as u32), x);
                }
            }
        }
    }

    /// What is found on the way is forgotten: it is of the check that asked.
    pub(super) fn forget_found(&self) {
        self.targets.take();
        self.by_shape.take();
        self.held.take();
    }

    /// Scan the initializers each class gives its own fields (`setup: F = (xs) => …`), and those
    /// it gives fields it inherits: they make function values and convert values too.
    fn scan_initializers(&mut self, cx: &Ctx) {
        // The classes of the modules the program has (`lazy_std::defs_of`).
        for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
            self.scan_fields(cx, DefId(i as u32));
        }
    }

    /// Scan the initializers type `d` gives its fields.
    pub(super) fn scan_fields(&mut self, cx: &Ctx, d: DefId) {
        let crate::defs::DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
            return;
        };
        let std = cx.scopes[a.module].is_std;
        let own = (a.fields.iter().skip(a.own_fields_start)).filter_map(|f| f.default.as_ref());
        let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
        for init in own.chain(redefined) {
            walk::expr(init, &mut Scan(cx, self, std, None, None));
        }
    }

    /// Class `d` and every class that extends it, directly or not.
    pub(super) fn below(&self, d: DefId) -> Vec<DefId> {
        let mut out = vec![];
        let mut work = vec![d];
        let mut seen = rustc_hash::FxHashSet::default();
        while let Some(c) = work.pop() {
            if seen.insert(c) {
                out.push(c);
                work.extend(self.subclasses.get(&c).into_iter().flatten().copied());
            }
        }
        out
    }

    /// The interfaces an `any` is converted to, and whether an extern may hand the program a value
    /// made outside it: what an interface's value may be beside its implementations'.
    pub(in crate::ownership) fn made_elsewhere(&self) -> (&[DefId], bool) {
        (&self.from_any, self.outside)
    }

    /// The function values the program and its packages make.
    pub(super) fn values(&self) -> &[DefId] {
        &self.values
    }

    /// The function values, each with a type it is made as.
    pub(super) fn made(&self) -> &[(DefId, TyId)] {
        &self.made
    }

    /// Is `g` a function value the program or a package makes?
    pub(super) fn is_value(&self, g: DefId) -> bool {
        self.index.has(g)
    }

    /// Does the program or a package store through an `any` anywhere?
    pub(super) fn stores_by_key(&self) -> bool {
        self.stores_by_key
    }
}

/// The scan of one definition's body; `.2`: the definition is std's; `.3`: the function whose
/// body it is, when it is the program's or a package's; `.4`: the function, of the unit checked.
struct Scan<'a>(
    &'a Ctx<'a>,
    &'a mut Literals,
    bool,
    Option<DefId>,
    Option<DefId>,
);

impl Visit for Scan<'_> {
    fn expr(&mut self, e: &Expr) {
        if let (E::Closure(k), Some(of)) = (&e.kind, self.4) {
            self.1.made_in.insert(*k, of);
        }
        if let Some(me) = self.3 {
            match &e.kind {
                E::New { def, .. } => {
                    if let Some(c) = super::reach::constructor(self.0, *def) {
                        self.1.calls.push((me, c));
                    }
                }
                E::Closure(k) => self.1.calls.push((me, *k)),
                E::Call { callee, args } => match callee {
                    Callee::Def(d, _) => self.1.calls.push((me, *d)),
                    Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                        let recv = args.first().map(|a| a.ty);
                        self.1.dispatch.push((me, callee.clone(), recv));
                    }
                    Callee::Indirect(_) => self.1.through_values.push(me),
                    Callee::Intrinsic(Intrinsic::AnyApply | Intrinsic::AnyApplyThis) => {
                        self.1.through_any.push(me)
                    }
                    Callee::Intrinsic(Intrinsic::AnySet) => self.1.store_sites.push(me),
                    _ => {}
                },
                _ => {}
            }
        }
        match &e.kind {
            E::Closure(g) | E::FnRef(g, _) if !self.2 => {
                self.1.values.push(*g);
                self.1.made.push((*g, e.ty));
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnySet),
                ..
            } if !self.2 => self.1.stores_by_key = true,
            E::ToDyn { expr, .. } if self.0.dynamic(e.ty).is_some() => self.1.to_any.push(expr.ty),
            E::AdtLit { def, fields, .. } => {
                for (k, v) in fields.iter().enumerate() {
                    self.1.store(self.0, *def, k as u32, v);
                }
            }
            // A field of an object type assigned later (`obj.render = (c) => …`).
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                let E::Field { base, index, .. } = &place.kind else {
                    return;
                };
                let t = match self.0.ty.kind(base.ty) {
                    TyKind::Option(inner, _) => *inner,
                    _ => base.ty,
                };
                if let TyKind::Adt(d, _) = self.0.ty.kind(t) {
                    self.1.store(self.0, *d, *index, value);
                }
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                ..
            } => {
                let t = match self.0.ty.kind(e.ty) {
                    TyKind::Option(inner, _) => *inner,
                    _ => e.ty,
                };
                if let TyKind::Dyn(iface, _) = self.0.ty.kind(t) {
                    self.1.from_any.push(*iface);
                }
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SpreadObject),
                ..
            } => {
                if let TyKind::Adt(d, _) = self.0.ty.kind(e.ty) {
                    self.1.spread.push(*d);
                }
            }
            _ => {}
        }
    }
}

/// The methods the call of `callee` with `args` (the receiver first) may run; `None` when they
/// are not known completely here.
pub(super) fn method_targets(
    cx: &Ctx,
    lits: &Literals,
    callee: &Callee,
    args: &[Expr],
) -> Option<Vec<Target>> {
    targets_for(cx, lits, callee, args.first().map(|a| a.ty))
}

/// [`method_targets`] of a call whose receiver (`args[0]`) has type `recv`.
pub(in crate::ownership) fn targets_for(
    cx: &Ctx,
    lits: &Literals,
    callee: &Callee,
    recv: Option<TyId>,
) -> Option<Vec<Target>> {
    let receiver = || recv.map(|t| cx.ty.kind(t).clone());
    let key = match callee {
        Callee::ParamMethod { iface, slot, .. } => Some((0, iface.0, *slot)),
        Callee::Dyn { slot, .. } => match receiver() {
            Some(TyKind::Dyn(iface, _)) => Some((1, iface.0, *slot)),
            _ => None,
        },
        Callee::Virtual { slot } => match receiver() {
            Some(TyKind::Adt(class, _)) => Some((2, class.0, *slot)),
            _ => None,
        },
        _ => None,
    };
    let key = key?;
    if let Some(t) = lits.targets.borrow().get(&key) {
        return t.clone();
    }
    let t = find_targets(cx, lits, callee, recv);
    lits.targets.borrow_mut().insert(key, t.clone());
    t
}

fn find_targets(
    cx: &Ctx,
    lits: &Literals,
    callee: &Callee,
    recv: Option<TyId>,
) -> Option<Vec<Target>> {
    let receiver = || recv.map(|t| cx.ty.kind(t).clone());
    let out = match callee {
        Callee::ParamMethod { iface, slot, .. } => implementations(cx, lits, *iface, *slot)?,
        Callee::Dyn { slot, .. } => match receiver() {
            Some(TyKind::Dyn(iface, _)) => implementations(cx, lits, iface, *slot)?,
            _ => return None,
        },
        Callee::Virtual { slot } => {
            let Some(TyKind::Adt(class, _)) = receiver() else {
                return None;
            };
            // The class and its subclasses, through the map the scan built.
            let mut out: Vec<Target> = (lits.below(class).into_iter())
                .filter_map(|c| cx.vtable_of(c)?.get(*slot as usize).map(|&m| (m, 0)))
                .collect();
            out.sort_by_key(|t| t.0 .0);
            out.dedup();
            out
        }
        _ => return None,
    };
    (!out.is_empty()).then_some(out)
}

/// The implementations of method `slot` of interface `iface`: a class's (or struct's) method,
/// or the functions an object type's literals store in the field of that name.
fn implementations(cx: &Ctx, lits: &Literals, iface: DefId, slot: u32) -> Option<Vec<Target>> {
    if lits.from_any.contains(&iface) {
        return None;
    }
    let name = &cx.iface(iface)?.methods.get(slot as usize)?.name;
    let mut out = vec![];
    for i in (cx.impls.iter()).filter(|i| i.iface == iface && cx.has_impl(i)) {
        let TyKind::Adt(d, _) = cx.ty.kind(i.ty) else {
            return None;
        };
        if !object_type(cx.adt(*d)?) {
            out.push((*i.methods.get(slot as usize)?, 0));
            continue;
        }
        out.extend(literal_fns(cx, lits, *d, name)?);
    }
    Some(out)
}

/// The methods classes have for a call of `callee` through an interface, for one whose targets
/// aren't known completely: those of the classes are, also std's (`IterableObject`, what
/// `{ [Symbol.iterator]() { … } }` is where an `Iterable` is expected).
pub(super) fn class_methods(cx: &Ctx, callee: &Callee, recv: Option<TyId>) -> Vec<DefId> {
    let (iface, slot) = match (callee, recv.map(|t| cx.ty.kind(t))) {
        (Callee::ParamMethod { iface, slot, .. }, _) => (*iface, *slot),
        (Callee::Dyn { slot, .. }, Some(TyKind::Dyn(iface, _))) => (*iface, *slot),
        _ => return vec![],
    };
    (cx.impls.iter().filter(|i| i.iface == iface))
        .filter(|i| match cx.ty.kind(i.ty) {
            TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| !object_type(a)),
            _ => false,
        })
        .filter_map(|i| i.methods.get(slot as usize).copied())
        .collect()
}

/// May a call of `callee` on a value of type `recv`, whose mode says that it changes its argument
/// `i`, do so in this program? By units the mode of a method of one of std's interfaces is joined
/// over every class of std that implements it (`ownership::mutation::iface_slots`), and the program
/// may have none that changes it: what counts is what the methods it has do, as in a check of the
/// whole program (`next()` of an `AsyncIterator`, which only std's streams change). Any other
/// call's mode says it.
pub(super) fn may_change(cx: &Ctx, callee: &Callee, recv: Option<TyId>, i: usize) -> bool {
    let (iface, slot) = match (callee, recv.map(|t| cx.ty.kind(t))) {
        (Callee::ParamMethod { iface, slot, .. }, _) => (*iface, *slot as usize),
        (Callee::Dyn { slot, .. }, Some(TyKind::Dyn(iface, _))) => (*iface, *slot as usize),
        _ => return true,
    };
    let default = match cx.iface(iface).and_then(|info| info.methods.get(slot)) {
        Some(m) if cx.is_frozen(iface) => m.default,
        _ => return true,
    };
    (cx.impls.iter())
        .filter(|im| im.iface == iface && cx.has_impl(im))
        .filter_map(|im| im.methods.get(slot).copied())
        .chain(default)
        .filter(|&d| cx.of_unit(d) || crate::body::lazy_std::walks(cx, d))
        .any(|d| implementation_modes(cx, d).get(i) == Some(&PassMode::BorrowMut))
}

/// The functions the literals of object type `d` store in field `name`; `None` when they are
/// not known completely.
pub(super) fn literal_fns(cx: &Ctx, lits: &Literals, d: DefId, name: &str) -> Option<Vec<Target>> {
    if lits.spread.contains(&d) {
        return None;
    }
    let k = cx.adt(d)?.fields.iter().position(|f| f.name == name)? as u32;
    let fns = lits.fields.get(&(d, k))?.as_ref()?;
    Some(fns.iter().map(|&g| (g, 1)).collect())
}

/// For a method `m` of an object type (the one sema makes to call the function in the field
/// of its name, which a call through an interface with one implementation calls directly):
/// `Some` of the functions it runs, `None` inside when they are not known completely.
pub(super) fn forwarded(cx: &Ctx, lits: &Literals, m: DefId) -> Option<Option<Vec<Target>>> {
    let f = cx.try_fn(m)?;
    let TyKind::Adt(d, _) = cx.ty.kind(f.this.as_ref()?.ty) else {
        return None;
    };
    if !object_type(cx.adt(*d)?) {
        return None;
    }
    let name = f.name.rsplit('.').next()?;
    Some(literal_fns(cx, lits, *d, name).filter(|t| !t.is_empty()))
}

/// Is `a` an object type (a literal's, `{ render(c) { … } }`, also one sema makes for an
/// interface it is written as), whose methods are the functions in its fields? A class or a
/// declared `struct` has methods of its own.
pub(super) fn object_type(a: &crate::defs::AdtInfo) -> bool {
    a.kind == AdtKind::Anon || (a.kind == AdtKind::Struct && a.decl.get().is_none())
}

/// Can extern `d` hand the program a value made outside it that may be a function: a host
/// import, or a package's native function returning an `any`, a function or an interface value?
/// std's own externs return data.
fn from_outside(cx: &Ctx, d: DefId, x: &crate::hir::ExternFnDef) -> bool {
    if x.host.is_some() {
        return true;
    }
    let std = cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_std);
    let open = cx.dynamic(x.ret).is_some()
        || matches!(cx.ty.kind(x.ret), TyKind::FnPtr { .. } | TyKind::Dyn(..));
    !std && open
}

/// The ADTs a value of an open type may be an object of when its object is not known: those the
/// program converts to a dynamic value, and the ones their fields hold, transitively (an object
/// reached through a member of a converted value: `o.inner.out = v`, `h.inner.run`).
pub(super) fn held_adts(cx: &mut Ctx, lits: &Literals) -> Vec<DefId> {
    if let Some(t) = &*lits.held.borrow() {
        return t.clone();
    }
    let mut seen: rustc_hash::FxHashSet<TyId> = rustc_hash::FxHashSet::default();
    let mut work: Vec<TyId> = lits.to_any.clone();
    let mut out = vec![];
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, _) => {
                out.push(d);
                let below: Vec<DefId> = lits.below(d).into_iter().filter(|&c| c != d).collect();
                work.extend(super::types::held_parts(cx, t, &below));
            }
            _ => work.extend(super::types::held_parts(cx, t, &[])),
        }
    }
    out.sort_by_key(|d| d.0);
    out.dedup();
    *lits.held.borrow_mut() = Some(out.clone());
    out
}

/// The non-static methods of class `c`, also those no subclass overrides (not in the vtable).
pub(super) fn methods_of(cx: &Ctx, c: DefId) -> Vec<DefId> {
    let mut methods: Vec<DefId> = (cx.adt(c).into_iter())
        .flat_map(|a| a.methods.values().filter(|m| !m.is_static).map(|m| m.def))
        .collect();
    if let Some(v) = cx.vtable_of(c) {
        methods.extend(v.iter().copied());
    }
    methods.sort_by_key(|m| m.0);
    methods
}

/// The operands of `AnyApply` (`f`, `text`) or `AnyApplyThis` (`f`, `this`, `text`) in front of
/// the arguments.
pub(super) fn any_apply_skip(i: Intrinsic) -> usize {
    match i {
        Intrinsic::AnyApplyThis => 3,
        _ => 2,
    }
}

/// The functions a call through a function value may run (#854; write-effects.md "Function
/// values"): those [`Read`] says, each of a type that accepts the call's (`want`: the function
/// type's parameters, or for a function read from an `any` the arguments' types before they were
/// converted). A method read from an `any` is one of the classes the program converts to `any`
/// or of the classes those hold ([`held_adts`]), bound to its object. A target's count is the
/// call's operands in front of the arguments it takes: `skip`, one less for a bound method.
/// `None` when a value made outside the program may be called.
pub(super) fn value_targets(
    cx: &mut Ctx,
    lits: &Literals,
    want: &[TyId],
    read: Read,
    skip: usize,
) -> Option<Vec<Target>> {
    if lits.outside {
        return None;
    }
    known_targets(cx, lits, want, read, skip)
}

/// [`value_targets`] among the functions the program and its packages make, whatever a call of one
/// made outside them runs.
pub(super) fn program_values(
    cx: &mut Ctx,
    lits: &Literals,
    want: &[TyId],
    read: Read,
) -> Vec<DefId> {
    let t = known_targets(cx, lits, want, read, 1).unwrap_or_default();
    t.into_iter().map(|(g, _)| g).collect()
}

fn known_targets(
    cx: &mut Ctx,
    lits: &Literals,
    want: &[TyId],
    read: Read,
    skip: usize,
) -> Option<Vec<Target>> {
    let key = (want.to_vec(), read);
    if let Some(t) = lits.by_shape.borrow().get(&key) {
        return Some(t.clone()?.into_iter().map(|(g, s)| (g, skip - s)).collect());
    }
    // The classes a value read from an `any` may be an object of: those converted, and what
    // they hold (`h.inner.run` of a converted `Holder`).
    let held = match read {
        Read::FromAny => held_adts(cx, lits),
        _ => vec![],
    };
    let mut t = find_values(cx, lits, want, &held, read);
    // The targets go in definition order, and the first one's reason is the one an error gives.
    // A whole-program check numbers the program's definitions before the std code lazy std
    // checks for it; in the app's stage of a check by units std's unit comes first: the
    // program's targets go first there too (a stable sort keeps each group's order).
    if cx.units_stage == crate::units::Stage::App {
        if let Some(list) = t.as_mut() {
            list.sort_by_key(|(g, _)| g.0 < cx.unit_base);
        }
    }
    lits.by_shape.borrow_mut().insert(key, t.clone());
    Some(t?.into_iter().map(|(g, s)| (g, skip - s)).collect())
}

/// The targets of [`value_targets`], each with 1 for a bound method (it takes one more of the
/// call's operands: its `this` stands where a value's call has an operand of its own), else 0.
fn find_values(
    cx: &Ctx,
    lits: &Literals,
    want: &[TyId],
    held: &[DefId],
    read: Read,
) -> Option<Vec<Target>> {
    let index = match read {
        Read::Typed => &lits.made_as,
        _ => &lits.index,
    };
    let (exact, loose) = (read == Read::Typed, read == Read::FromAny);
    let candidates = index.candidates(cx, want, loose);
    crate::check_work::add_keyed_work(candidates.len() as u64 + 1);
    let mut out: Vec<Target> = vec![];
    let mut seen = rustc_hash::FxHashSet::default();
    for i in candidates {
        if fits(cx, index.params(i), want, exact, loose) && seen.insert(index.value(i)) {
            out.push((index.value(i), 0));
        }
    }
    seen.clear();
    for &c in held {
        for m in methods_of(cx, c) {
            let Some(Def::Fn(f)) = &cx.defs[m.0 as usize] else {
                continue;
            };
            let new = seen.insert(m) && !lits.index.has(m);
            let params: Vec<TyId> = f.params.iter().skip(1).map(|p| p.ty).collect();
            if new && !f.params.is_empty() && fits(cx, &params, want, false, loose) {
                out.push((m, 1));
            }
        }
    }
    Some(out)
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Literals {
        fields, methods, spread, from_any, values, made, to_any, outside, stores_by_key, targets,
        subclasses, by_shape, index, made_as, held, calls, dispatch, through_values, through_any, made_in,
        store_sites,
    }
}
crate::units::codec::enums! {
    Read {
        0 => Typed,
        1 => Untyped,
        2 => FromAny,
    }
}

/// For a dispatched call whose targets are not known completely ([`targets_for`] gives `None`:
/// an `any` converted to the interface, a literal storing a value that is not a function): what
/// it may run by its method's name, the program's methods of that name and the functions its
/// object literals store in a field of that name, and when one stores another value there (a
/// parameter), every function value the program makes that fits the field's function type
/// (every one when the field is not of a function type). `None` when the name is not known
/// either.
pub(in crate::ownership) fn targets_by_name(
    cx: &Ctx,
    (lits, by_name): (&Literals, &ByName),
    callee: &Callee,
    recv: Option<TyId>,
) -> Option<Vec<Target>> {
    let (_, name) = method_name(cx, callee, recv)?;
    if let Some(t) = by_name.found.borrow().get(&name) {
        return t.clone();
    }
    let t = find_by_name(cx, lits, by_name.methods.get_or_init(|| methods(cx)), &name);
    by_name.found.borrow_mut().insert(name, t.clone());
    t
}

/// The methods of the program and its packages, by name.
fn methods(cx: &Ctx) -> FxHashMap<String, Vec<DefId>> {
    crate::check_work::add_lock_steps(cx.fn_defs.len() as u64);
    let mut out: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
    for &d in &cx.fn_defs {
        let info = cx.fn_info(d);
        if info.this.is_none() || cx.scopes[info.module].is_std {
            continue;
        }
        if let Some((_, m)) = info.name.rsplit_once('.') {
            out.entry(m.to_string()).or_default().push(d);
        }
    }
    out
}

fn find_by_name(
    cx: &Ctx,
    lits: &Literals,
    methods: &FxHashMap<String, Vec<DefId>>,
    name: &str,
) -> Option<Vec<Target>> {
    let mut out: Vec<Target> = (methods.get(name).into_iter().flatten())
        .map(|&d| (d, 0))
        .collect();
    // The function types of the fields whose literals store another value (a parameter:
    // `{ fire: c }`): such a field may hold any function value of the program that fits it.
    let mut unknown: Vec<Vec<TyId>> = vec![];
    let mut any_shape = false;
    for (&(d, k), fns) in &lits.fields {
        let field = cx.adt(d).and_then(|a| a.fields.get(k as usize));
        match (field, fns) {
            (Some(f), Some(fns)) if f.name == name => out.extend(fns.iter().map(|&g| (g, 1))),
            (Some(f), None) if f.name == name => match cx.ty.kind(f.ty) {
                TyKind::FnPtr { params, .. } => unknown.push(params.clone()),
                // Not a function type (an `any`): a function of any shape.
                _ => any_shape = true,
            },
            _ => {}
        }
    }
    if any_shape {
        let values = lits.values().iter().copied();
        let ours = values.filter(|&g| !cx.scopes[cx.fn_info(g).module].is_std);
        out.extend(ours.map(|g| (g, 1)));
    }
    for want in &unknown {
        let fit = find_values(cx, lits, want, &[], Read::Untyped).unwrap_or_default();
        let ours = fit
            .into_iter()
            .filter(|&(g, _)| !cx.scopes[cx.fn_info(g).module].is_std);
        out.extend(ours.map(|(g, _)| (g, 1)));
    }
    out.sort_by_key(|t| t.0 .0);
    out.dedup();
    (!out.is_empty()).then_some(out)
}

/// The name of the method a dispatched call runs, with the name of the interface or class it
/// belongs to: `("Firer", "fire")`. `None` when the receiver's type does not say.
pub(in crate::ownership) fn method_name(
    cx: &Ctx,
    callee: &Callee,
    recv: Option<TyId>,
) -> Option<(String, String)> {
    let receiver = || recv.map(|t| cx.ty.kind(t).clone());
    let iface_method = |iface: DefId, slot: u32| {
        let i = cx.iface(iface)?;
        Some((i.name.clone(), i.methods.get(slot as usize)?.name.clone()))
    };
    match callee {
        Callee::ParamMethod { iface, slot, .. } => iface_method(*iface, *slot),
        Callee::Dyn { slot, .. } => match receiver() {
            Some(TyKind::Dyn(iface, _)) => iface_method(iface, *slot),
            _ => None,
        },
        Callee::Virtual { slot } => match receiver() {
            Some(TyKind::Adt(class, _)) => {
                let m = *cx.vtable_of(class)?.get(*slot as usize)?;
                let (owner, name) = cx.fn_info(m).name.rsplit_once('.')?;
                Some((owner.to_string(), name.to_string()))
            }
            _ => None,
        },
        _ => None,
    }
}
