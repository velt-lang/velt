//! User code that runs without a call in the HIR: what lowering, its glue and the runtime call
//! on their own. The analysis counts each as a call, so a right-hand side reaching one is
//! checked like one that calls the code itself.
//!
//! The complete list (every place lowering or the runtime runs a function body that no HIR
//! `Callee` names; a new one must be added here):
//!
//! 1. **Class hooks called by formatting and serialising glue** (`hir::AdtDef::to_string`,
//!    `to_json`, `inspect`): `String(x)`, template literals, `+` on a string and `join` /
//!    `toString` of arrays (std code over a `T`) call `toString()`; `JSON.stringify` calls
//!    `toJSON()`; `console.log` / `console.error` call `[INSPECT]()`, all for the value and for
//!    every value it holds. Counted for the arguments of the intrinsics in [`glue_args`] whose
//!    type reaches a class with such a method ([`Implicit::reach`]).
//! 2. **A class's own `clone()`**, which a deep copy calls instead of copying a resource owner
//!    field by field (velt_vir transfer.rs `own_clone`): `x.clone()` (`Intrinsic::Clone`), a
//!    transfer to another task (`Transfer`, `spawn`, channels, `shared`, `Mutex`, promise
//!    combinators, the arguments of an async call): for `spawn`, the arguments and receiver of
//!    the call it starts, whatever the callee (a function value, a vtable or interface method:
//!    velt_vir `async_fn/spawn.rs` `transfer_call`), the captures of an async closure, and
//!    either branch of a conditional. Counted like the hooks of 1.
//! 3. **`[Symbol.dispose]()`, run by drop glue** (`hir::AdtDef::dispose`): wherever a value is
//!    dropped (the end of its variable's scope, a temporary, the old value an assignment
//!    replaces, an element an array operation removes, a closure's environment, a `using`
//!    declaration). Counted for every local of a function and every value an expression
//!    computes (not a place it reads) whose type reaches a class with that method; a generic
//!    type by the type arguments of the call, a function value by what closures capture.
//! 4. **Generator bodies, run by a resume** (`Intrinsic::GeneratorResume`, `GeneratorReturn`,
//!    their async forms; `next()`, `return()`, `for...of`, spread and `Array.from` reach them
//!    through std's `Generator`), and by a generator's drop (its `[Symbol.dispose]()` runs the
//!    body's `finally` blocks, 3). A resume may run the body of any generator function in the
//!    program, so each counts as a function value too (its calls of its own parameters run
//!    anything its callers could pass).
//! 5. **Initializers evaluated where they are used**: a module constant's initializer at each
//!    read (`E::Global`), and field initializers by `new` / an object literal of a class that
//!    has no constructor of its own to run them. Each is scanned as a function of its own
//!    (stored in the slot of the constant's or the type's `DefId`).
//! 6. **Function values called by glue or the runtime** (thunks of named functions, promise
//!    reactions, timers, `http` handlers, `Mutex.with`, `attempt`, sort comparators,
//!    `Map`/`Set` callbacks, iterator helpers): always a function value some code passed, so
//!    already counted where it is passed or created (`Effects::callbacks`, `Effects::values`).
//! 7. **Async bodies after a suspension**: only at an `await` (`Effects::anything`).
//!
//! 8. **Releasing a weakly held object** (std/lang/hooks/weak_maps.velt, docs/internals/design/weak-refs.md):
//!    when a `WeakMap` key's last reference goes, the runtime removes its entries from every map
//!    and drops their values (their `[Symbol.dispose]()`, 3); dropping a map (std's
//!    `WeakMap[Symbol.dispose]`, an extern call) drops all its values. So a value of a key type
//!    reaches what the values of the maps keyed by it reach, and a `WeakMap<K, V>` what a `V`
//!    does. The maps are found by their `new WeakMap<K, V>()` ([`weak_entries`]); a key type that
//!    is a type parameter makes every object type a possible key. `WeakSet` and `WeakRef` own
//!    nothing they could drop.
//!
//! Lowering also calls std methods from glue (`Map` methods for equality and hashing of
//! dictionaries, `Record[RECORD_POSITIONS]` / `[RECORD_DECODED]` / `set` for JSON): std code that runs no
//! user code. Equality, hashing, sharing and truthiness are generated and call nothing.

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};

pub(super) use super::glue_args::glue_args;

/// The methods glue calls on a class (1 and 2).
const GLUE_HOOKS: [&str; 4] = ["toString", "toJSON", crate::hooks::INSPECT, "clone"];

/// What dropping, formatting or copying a value of some type may reach.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Reach {
    /// Classes with hooks (and their relatives, which a value of the type may be).
    adts: BTreeSet<DefId>,
    /// A type parameter: whatever the type arguments the program passes reach.
    param: bool,
    /// A function value: whatever a closure's captured values reach.
    fns: bool,
}

impl Reach {
    fn add(&mut self, o: &Reach) {
        self.adts.extend(o.adts.iter().copied());
        self.param |= o.param;
        self.fns |= o.fns;
    }
}

/// What the type parameters of an object type being walked stand for: its arguments. An argument is
/// walked where a field has its type, and not at all for a class that has no such field
/// (`WeakRef<T>`): walked at every use of the class, the arguments of classes that refer to each
/// other took a walk down every simple path through them.
#[derive(Clone)]
struct Args {
    /// The number of these arguments ([`Implicit::numbers`]).
    number: u32,
    given: std::rc::Rc<Vec<Arg>>,
}

/// One of [`Args`]: the argument, what its own type parameters stand for (`None`: it has none, or
/// they are not known), and how many object types were being walked where it was given.
#[derive(Clone)]
struct Arg {
    ty: TyId,
    env: Option<Args>,
    depth: usize,
}

/// A type and the number of what its type parameters stand for (`None`: it has none, or they are
/// not known).
type Walked = (TyId, Option<u32>);

/// The implicit calls of the program: the hooks of each class, its generator functions and the
/// initializers that run code.
pub(crate) struct Implicit {
    /// Each class with a hook, and the hooks of its family (bases and subclasses, which a value
    /// of it may be or inherit from): `[Symbol.dispose]()`, and the glue hooks.
    hooks: FxHashMap<DefId, (Vec<DefId>, Vec<DefId>)>,
    /// Each class's subclasses (transitively).
    family: FxHashMap<DefId, Vec<DefId>>,
    /// The places in `Ctx::impls` of each interface's implementations, in order: a walk asks at every
    /// interface it meets, and by units the table has the implementations of all of std.
    impls: FxHashMap<DefId, Vec<usize>>,
    /// Every generator function (4).
    pub(crate) generators: Vec<DefId>,
    /// The types of the values closures capture.
    captures: Vec<TyId>,
    /// Some closure captures a value whose type may reach a hook.
    captures_reach: bool,
    /// The prelude's `WeakMap` class.
    weak_map: Option<DefId>,
    /// The key and value types of the program's weak maps (8): a key `None` is a type
    /// parameter (any object may be a key).
    weak_entries: Vec<(Option<TyId>, TyId)>,
    /// [`Reach`] of each type seen without type arguments known (types mentioning type
    /// parameters keep them as [`Reach::param`]).
    memo: RefCell<FxHashMap<TyId, Rc<Reach>>>,
    /// The lowest position on the walk's stack, from 1, a walk below the current object type
    /// found its way back to (`usize::MAX`: none; 0: it left out what `visited` has, so nothing
    /// around it is complete): a type whose walk returned to no type above it is complete, and
    /// its [`Reach`] goes into `memo` (#859: types sharing parts are walked once).
    cut: std::cell::Cell<usize>,
    /// The object types this walk has entered, each with what its type parameters stand for.
    /// All of a walk's results reach its one [`Reach`], so a second visit adds nothing, and
    /// without this a walk goes down every simple path through types that refer to each other.
    /// A type's own [`Reach`] misses what the first visit found, so a second visit stops `memo`
    /// from storing the types around it (`cut`).
    visited: RefCell<FxHashSet<Walked>>,
    /// The number of each list of type arguments met, where an argument is told by its type and the
    /// number of what that one's type parameters stand for.
    numbers: RefCell<FxHashMap<Vec<Walked>, u32>>,
    /// The complete [`Reach`] of the types of several parts ([`Self::parts_in`]), each with what
    /// its type parameters stand for.
    parts: RefCell<FxHashMap<Walked, Reach>>,
    /// [`Self::hooks_reached`] of each type asked about, and of every type with a type parameter.
    reached: RefCell<FxHashMap<TyId, Rc<[DefId]>>>,
    every: std::cell::OnceCell<Rc<[DefId]>>,
}

impl Implicit {
    /// `weak_entries`: [`weak_entries`] of the program.
    pub(crate) fn new(cx: &Ctx, weak_entries: Vec<(Option<TyId>, TyId)>) -> Implicit {
        let mut own: FxHashMap<DefId, (Vec<DefId>, Vec<DefId>)> = FxHashMap::default();
        let mut bases: Vec<(DefId, DefId)> = Vec::new();
        // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's unit
        // holds every module, and reading a definition decodes it).
        for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
            let DefInfo::Adt(a) = &cx.info[i] else {
                continue;
            };
            let d = DefId(i as u32);
            let get = |n: &str| a.methods.get(n).filter(|m| !m.is_static).map(|m| m.def);
            let dispose: Vec<DefId> = get(crate::collect::DISPOSE).into_iter().collect();
            let glue: Vec<DefId> = GLUE_HOOKS.iter().filter_map(|n| get(n)).collect();
            if !dispose.is_empty() || !glue.is_empty() {
                own.insert(d, (dispose, glue));
            }
            if let Some(&TyKind::Adt(b, _)) = a.base.map(|b| cx.ty.kind(b)) {
                bases.push((d, b));
            }
        }
        // Family: a class's bases and its subclasses, transitively.
        let parent: FxHashMap<DefId, DefId> = bases.iter().copied().collect();
        let mut children: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for &(d, b) in &bases {
            children.entry(b).or_default().push(d);
        }
        let family: FxHashMap<DefId, Vec<DefId>> = parent
            .keys()
            .chain(children.keys())
            .map(|&d| {
                let mut v = vec![d];
                let mut x = d;
                while let Some(&b) = parent.get(&x) {
                    if v.contains(&b) {
                        break;
                    }
                    v.push(b);
                    x = b;
                }
                let mut work = vec![d];
                while let Some(x) = work.pop() {
                    for &c in children.get(&x).into_iter().flatten() {
                        if !v.contains(&c) {
                            v.push(c);
                            work.push(c);
                        }
                    }
                }
                (d, v)
            })
            .collect();
        let mut hooks: FxHashMap<DefId, (Vec<DefId>, Vec<DefId>)> = FxHashMap::default();
        for (&d, h) in &own {
            for &m in family.get(&d).map_or(&[d][..], |v| &v[..]) {
                let e = hooks.entry(m).or_default();
                e.0.extend(&h.0);
                e.1.extend(&h.1);
            }
        }
        let mut generators = Vec::new();
        let mut captures = Vec::new();
        // In a check by units, std's code the program has (`lazy_std::walks`).
        for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
            let Some(Def::Fn(f)) = &cx.defs[i] else {
                continue;
            };
            if f.is_generator {
                generators.push(DefId(i as u32));
            }
            for c in &f.captures {
                if let Some(l) = f.body.locals.get(c.inner.0 as usize) {
                    captures.push(l.ty);
                }
            }
        }
        captures.sort();
        captures.dedup();
        let mut impls: FxHashMap<DefId, Vec<usize>> = FxHashMap::default();
        for (at, imp) in cx.impls.iter().enumerate() {
            impls.entry(imp.iface).or_default().push(at);
        }
        let weak_map = cx.prelude_adt("WeakMap");
        let mut im = Implicit {
            hooks,
            family,
            impls,
            generators,
            captures,
            weak_map,
            weak_entries,
            captures_reach: false,
            memo: RefCell::new(FxHashMap::default()),
            cut: std::cell::Cell::new(usize::MAX),
            visited: RefCell::default(),
            numbers: RefCell::default(),
            parts: RefCell::default(),
            reached: RefCell::default(),
            every: Default::default(),
        };
        im.captures_reach = im.captures.iter().any(|&t| {
            let r = im.reach(cx, t);
            !r.adts.is_empty() || r.param
        });
        im
    }

    /// May dropping, formatting or copying a value of type `t` run user code?
    pub(super) fn maybe(&self, cx: &Ctx, t: TyId) -> bool {
        let r = self.reach(cx, t);
        !r.adts.is_empty() || r.param || (r.fns && self.captures_reach)
    }

    /// What a value of type `t` reaches (memoized).
    pub(super) fn reach(&self, cx: &Ctx, t: TyId) -> Rc<Reach> {
        if let Some(r) = self.memo.borrow().get(&t) {
            return r.clone();
        }
        let mut r = Reach::default();
        self.visited.borrow_mut().clear();
        self.reach_in(cx, t, None, &mut Vec::new(), &mut r);
        let r = Rc::new(r);
        self.memo.borrow_mut().insert(t, r.clone());
        r
    }

    /// Adds what `t` reaches to `out`; `env`: what the type parameters stand for (`None`: not
    /// known, [`Reach::param`]); `stack`: the object types being walked (a type reached again
    /// adds nothing new).
    fn reach_in(
        &self,
        cx: &Ctx,
        t: TyId,
        env: Option<&Args>,
        stack: &mut Vec<DefId>,
        out: &mut Reach,
    ) {
        match cx.ty.kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Error
            | TyKind::Symbol
            | TyKind::Ptr(_)
            | TyKind::Simd(_)
            | TyKind::Literal(_) => {}
            TyKind::Param(i) => match env.and_then(|e| e.given.get(*i as usize)) {
                Some(a) => self.arg_in(cx, a, stack, out),
                None => out.param = true,
            },
            TyKind::FnPtr { .. } | TyKind::Closure(_) => out.fns = true,
            TyKind::Array(x) => {
                let x = *x;
                self.weak_values(cx, t, None, stack, out);
                self.reach_in(cx, x, env, stack, out)
            }
            TyKind::Option(x, _) | TyKind::Shared(x) => self.reach_in(cx, *x, env, stack, out),
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                self.parts_in(cx, t, &[*a, *b], env, stack, out)
            }
            TyKind::Tuple(ts) => self.parts_in(cx, t, ts, env, stack, out),
            // A deferred type is made of its arguments, and may hold functions of them.
            TyKind::Op(_, args) => {
                self.parts_in(cx, t, args, env, stack, out);
                out.fns = true;
            }
            TyKind::Adt(d, args) => {
                let (d, args) = (*d, args.clone());
                if let Some(at) = stack.iter().position(|x| *x == d) {
                    self.cut.set(self.cut.get().min(at + 1));
                    // The same definition with other type arguments (`Box<Hooked>` inside
                    // `Box<number>`): the walk on the stack covers its fields, not what its
                    // arguments reach.
                    for &a in &args {
                        self.reach_in(cx, a, env, stack, out);
                    }
                    return;
                }
                // A type without type parameters reaches the same whatever `env` is.
                let concrete = !super::has_params(cx, t);
                if concrete {
                    if let Some(r) = self.memo.borrow().get(&t) {
                        out.add(r);
                        return;
                    }
                }
                crate::check_work::add_type_search(1);
                let key = (t, env.filter(|_| !concrete).map(|e| e.number));
                if !self.visited.borrow_mut().insert(key) {
                    self.cut.set(0);
                    return;
                }
                let depth = stack.len();
                let outer = self.cut.replace(usize::MAX);
                let mut mine = Reach::default();
                self.adt_reach(cx, (t, d, &args), env, stack, &mut mine);
                let cut = self.cut.get();
                self.cut.set(outer.min(cut));
                if concrete && cut > depth {
                    self.memo.borrow_mut().insert(t, Rc::new(mine.clone()));
                }
                out.add(&mine);
            }
            TyKind::Dyn(i, _) => {
                for &at in self.impls.get(i).into_iter().flatten() {
                    crate::check_work::add_impls_walked(1);
                    let imp = &cx.impls[at];
                    if cx.has_impl(imp) {
                        self.reach_in(cx, imp.ty, None, stack, out);
                    }
                }
            }
        }
    }

    /// [`Self::reach_in`] of `t`, a type of several `parts`: walked once. Each part may be the
    /// next one twice (`[L, L]`), and a walk of each doubles with every level.
    fn parts_in(
        &self,
        cx: &Ctx,
        t: TyId,
        parts: &[TyId],
        env: Option<&Args>,
        stack: &mut Vec<DefId>,
        out: &mut Reach,
    ) {
        // A type without type parameters reaches the same whatever `env` is.
        let known = env.filter(|_| super::has_params(cx, t)).map(|e| e.number);
        let key = (t, known);
        if let Some(r) = self.parts.borrow().get(&key) {
            out.add(r);
            return;
        }
        if self.visited.borrow().contains(&key) {
            self.cut.set(0);
            return;
        }
        let outer = self.cut.replace(usize::MAX);
        let mut mine = Reach::default();
        for &x in parts {
            self.reach_in(cx, x, env, stack, &mut mine);
        }
        let cut = self.cut.get();
        self.cut.set(outer.min(cut));
        out.add(&mine);
        // One that came back to a type on the stack is not complete: seen in this walk only.
        match cut > stack.len() {
            true => drop(self.parts.borrow_mut().insert(key, mine)),
            false => drop(self.visited.borrow_mut().insert(key)),
        }
    }

    /// [`Self::reach_in`] of the object type `t` (`d` with `args`), not on the stack.
    fn adt_reach(
        &self,
        cx: &Ctx,
        (t, d, args): (TyId, DefId, &[TyId]),
        env: Option<&Args>,
        stack: &mut Vec<DefId>,
        out: &mut Reach,
    ) {
        let given = self.args(cx, args, env, stack.len());
        stack.push(d);
        // A weak map drops its values (8).
        if Some(d) == self.weak_map {
            if let Some(v) = given.given.get(1) {
                self.arg_in(cx, v, stack, out);
            }
        } else if self.weak_map.is_some_and(|w| cx.class_extends(d, w)) {
            // A subclass of one: its base class, in terms of its own type parameters.
            if let Some(b) = cx.adt(d).and_then(|a| a.base) {
                self.reach_in(cx, b, Some(&given), stack, out);
            }
        }
        self.weak_values(cx, t, Some(d), stack, out);
        let family = self.family.get(&d).cloned().unwrap_or_else(|| vec![d]);
        for m in family {
            if let Some(h) = self.hooks.get(&m) {
                if !h.0.is_empty() || !h.1.is_empty() {
                    out.adts.insert(m);
                }
            }
            // A relative's fields: its own type parameters are not this type's.
            let e = if m == d { Some(&given) } else { None };
            for f in field_tys(cx, m) {
                self.reach_in(cx, f, e, stack, out);
            }
        }
        stack.pop();
    }

    /// [`Self::reach_in`] of the type argument `a`, with the object types that were being walked
    /// where it was given: the ones since then are not around it.
    fn arg_in(&self, cx: &Ctx, a: &Arg, stack: &mut Vec<DefId>, out: &mut Reach) {
        let inner = stack.split_off(a.depth.min(stack.len()));
        self.reach_in(cx, a.ty, a.env.as_ref(), stack, out);
        stack.extend(inner);
    }

    /// The type arguments `args`, given in a type whose own type parameters stand for `env`, with
    /// `depth` object types being walked.
    fn args(&self, cx: &Ctx, args: &[TyId], env: Option<&Args>, depth: usize) -> Args {
        let arg = |&ty: &TyId| {
            if let (TyKind::Param(i), Some(env)) = (cx.ty.kind(ty), env) {
                if let Some(outer) = env.given.get(*i as usize) {
                    return outer.clone();
                }
            }
            let env = env.filter(|_| super::has_params(cx, ty)).cloned();
            Arg { ty, env, depth }
        };
        let given: Vec<Arg> = args.iter().map(arg).collect();
        let key = (given.iter())
            .map(|a| (a.ty, a.env.as_ref().map(|e| e.number)))
            .collect();
        let mut numbers = self.numbers.borrow_mut();
        let next = numbers.len() as u32;
        Args {
            number: *numbers.entry(key).or_insert(next),
            given: Rc::new(given),
        }
    }

    /// What releasing a value of type `t` (an object type `d`, or an array) as a weak map's key
    /// drops: the values of the maps it may be a key of (8).
    fn weak_values(
        &self,
        cx: &Ctx,
        t: TyId,
        d: Option<DefId>,
        stack: &mut Vec<DefId>,
        out: &mut Reach,
    ) {
        for &(k, v) in &self.weak_entries {
            let key = match k {
                None => true,
                Some(k) => {
                    k == t
                        || matches!((cx.ty.kind(k), d), (TyKind::Adt(kd, _), Some(d)) if *kd == d)
                }
            };
            if key {
                self.reach_in(cx, v, None, stack, out);
            }
        }
    }

    /// Every hook a value of type `t` may run when it is dropped, formatted, serialised or
    /// copied, with no type arguments known: a type parameter may run any class's. A function
    /// value's captures are left to the closure that captures them (module_state.rs counts what
    /// a closure's body handles where the closure is made). In order, each once; the same list for
    /// the same type.
    pub(crate) fn hooks_reached(&self, cx: &Ctx, t: TyId) -> Rc<[DefId]> {
        if let Some(known) = self.reached.borrow().get(&t) {
            return known.clone();
        }
        let list = |mut of: Vec<DefId>| -> Rc<[DefId]> {
            of.sort_unstable();
            of.dedup();
            of.into()
        };
        let r = self.reach(cx, t);
        let hooks = match r.param {
            true => (self.every)
                .get_or_init(|| {
                    let all = self.hooks.values().flat_map(|(d, g)| d.iter().chain(g));
                    list(all.copied().collect())
                })
                .clone(),
            false => {
                let mut v = self.hooks_of(&r, true);
                v.extend(self.hooks_of(&r, false));
                list(v)
            }
        };
        self.reached.borrow_mut().insert(t, hooks.clone());
        hooks
    }

    /// The `[Symbol.dispose]()` hooks (`dispose`) or glue hooks of the classes in `r`.
    pub(super) fn hooks_of(&self, r: &Reach, dispose: bool) -> Vec<DefId> {
        let pick = |h: &(Vec<DefId>, Vec<DefId>)| if dispose { h.0.clone() } else { h.1.clone() };
        r.adts
            .iter()
            .filter_map(|d| self.hooks.get(d))
            .flat_map(pick)
            .collect()
    }

    /// May what reaches `r` reach more than its type says: one with a type parameter in it, or a
    /// function value that captures something ([`Self::open`])?
    pub(super) fn is_open(&self, r: &Reach) -> bool {
        r.param || (r.fns && self.captures_reach)
    }

    /// What a type parameter or a function value may reach: what any type argument the program
    /// passes and any captured value reaches.
    pub(super) fn open(&self, cx: &Ctx, args: &FxHashSet<TyId>) -> Reach {
        let mut r = Reach::default();
        for &t in args.iter().chain(&self.captures) {
            r.add(&self.reach(cx, t));
        }
        r.param = false;
        r.fns = false;
        r
    }
}

/// The key and value types of every `new WeakMap<K, V>()` in the program (8), also of a
/// subclass (`new Cache()` with `class Cache extends WeakMap<K, V>`); a key `None` for one that
/// mentions a type parameter.
pub(crate) fn weak_entries(cx: &mut Ctx) -> Vec<(Option<TyId>, TyId)> {
    struct Find<'a, 'm> {
        cx: &'a Ctx<'m>,
        map: DefId,
        /// The class types made with `new` that are a weak map or extend one.
        made: Vec<TyId>,
    }
    impl crate::visit_ref::Visit for Find<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            if let E::New { def, .. } = &e.kind {
                if self.cx.class_extends(*def, self.map) && !self.made.contains(&e.ty) {
                    self.made.push(e.ty);
                }
            }
        }
    }
    let Some(map) = cx.prelude_adt("WeakMap") else {
        return vec![];
    };
    // Read in place (`crate::visit_ref`): a check by units reads a finished unit's bodies and
    // never writes them (`crate::units`).
    let made = {
        let mut f = Find {
            cx,
            map,
            made: vec![],
        };
        // In a check by units, std's code the program has (`lazy_std::walks`).
        for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
            if let Some(Def::Fn(fd)) = cx.defs.get(i).and_then(|d| d.as_ref()) {
                crate::visit_ref::block(&fd.body.block, &mut f);
            }
        }
        f.made
    };
    let mut out = vec![];
    for t in made {
        let Some((root, _)) = cx.weak_root(t) else {
            continue;
        };
        if let TyKind::Adt(_, args) = cx.ty.kind(root) {
            if let [k, v] = *args.as_slice() {
                let mut ps = vec![];
                crate::types::collect_params(&cx.ty, k, &mut ps);
                let k = ps.is_empty().then_some(k);
                if !out.contains(&(k, v)) {
                    out.push((k, v));
                }
            }
        }
    }
    out
}

fn field_tys(cx: &Ctx, d: DefId) -> Vec<TyId> {
    match cx.info.get(d.0 as usize) {
        Some(DefInfo::Adt(a)) => a.fields.iter().map(|f| f.ty).collect(),
        Some(DefInfo::Enum(e)) => e.variants.iter().flat_map(|v| v.payload.clone()).collect(),
        _ => vec![],
    }
}

/// Does an object type's literal or `new` evaluate field initializers itself (no constructor
/// runs them)?
pub(super) fn has_field_inits(cx: &Ctx, d: DefId) -> bool {
    matches!(cx.info.get(d.0 as usize), Some(DefInfo::Adt(a))
        if a.fields.iter().any(|f| f.default.is_some()) || !a.redefined.is_empty())
}

/// Does intrinsic `i` resume a generator (4)?
pub(crate) fn resumes(i: Intrinsic) -> bool {
    matches!(
        i,
        Intrinsic::GeneratorResume
            | Intrinsic::GeneratorReturn
            | Intrinsic::GeneratorResumeWith
            | Intrinsic::GeneratorThrow
            | Intrinsic::YieldDelegate
            | Intrinsic::AsyncGeneratorResume
            | Intrinsic::AsyncGeneratorReturn
            | Intrinsic::AsyncGeneratorDispose
            | Intrinsic::GeneratorDispose
    )
}

/// Is `e` a place read (its value is dropped by whatever holds it, not here)?
pub(super) fn is_place(e: &Expr) -> bool {
    match &e.kind {
        E::Local(..) | E::Field { .. } | E::Index { .. } | E::Lit(_) => true,
        E::UnwrapSome(x, _) | E::Downcast(x) | E::Upcast(x) | E::UnwrapVariant { expr: x, .. } => {
            is_place(x)
        }
        _ => false,
    }
}

/// The types of the values a glue intrinsic's argument hands it (into `out`): the argument
/// itself; the arguments of a call it makes, whatever the callee (an async call's arguments
/// and receiver, `args[0]`, are transferred when it is spawned: velt_vir `async_fn/spawn.rs`,
/// `dynamic_call` too), the function value of a call through one, and a closure's captures
/// (`spawn(async () => …)`); through either branch of a conditional (`spawn_if`) and a block
/// that only holds a value.
pub(super) fn glue_types(cx: &Ctx, a: &Expr, out: &mut Vec<TyId>) {
    out.push(a.ty);
    match &a.kind {
        E::Call { callee, args } => {
            out.extend(args.iter().map(|x| x.ty));
            if let Callee::Indirect(f) = callee {
                glue_types(cx, f, out);
            }
        }
        E::New { args, .. } => out.extend(args.iter().map(|x| x.ty)),
        E::If { then, els, .. } => {
            glue_types(cx, then, out);
            glue_types(cx, els, out);
        }
        E::Block(b) if b.stmts.is_empty() => {
            if let Some(v) = &b.value {
                glue_types(cx, v, out);
            }
        }
        E::Closure(d) => {
            if let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) {
                for c in &f.captures {
                    out.extend(f.body.locals.get(c.inner.0 as usize).map(|l| l.ty));
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defs::{EnumInfo, VariantInfo};
    use velt_common::{FileId, Span};

    /// Three types with one part each: `A` holds a `B`, which has a hook and holds an `A`, and `X`
    /// holds a `B`.
    fn program() -> (Ctx<'static>, [TyId; 3]) {
        let mut cx = Ctx::new(&[], 0);
        let [a, b, x] = [0, 1, 2].map(|i| cx.ty.intern(TyKind::Adt(DefId(i), vec![])));
        for (name, part) in [("A", b), ("B", a), ("X", b)] {
            cx.info.push(DefInfo::Enum(Box::new(EnumInfo {
                name: name.into(),
                qual_name: name.into(),
                span: Span::new(FileId(0), 0, 0),
                generics: Default::default(),
                variants: vec![VariantInfo {
                    name: "part".into(),
                    payload: vec![part],
                    discriminant: 0,
                    str_value: None,
                }],
                is_union: false,
                decl: None,
            })));
        }
        (cx, [a, b, x])
    }

    fn implicit() -> Implicit {
        Implicit {
            hooks: FxHashMap::from_iter([(DefId(1), (vec![DefId(9)], vec![]))]),
            family: Default::default(),
            impls: Default::default(),
            generators: vec![],
            captures: vec![],
            captures_reach: false,
            weak_map: None,
            weak_entries: vec![],
            memo: Default::default(),
            cut: std::cell::Cell::new(usize::MAX),
            visited: Default::default(),
            numbers: RefCell::default(),
            parts: Default::default(),
            reached: Default::default(),
            every: Default::default(),
        }
    }

    /// A program's bodies ask about the same few types over and over: each is answered once, and all
    /// that hold a type parameter share one list.
    #[test]
    fn the_hooks_of_a_type_are_gathered_once() {
        let (mut cx, [a, b, _]) = program();
        let [t, u] = [0, 1].map(|i| cx.ty.intern(TyKind::Param(i)));
        let list = cx.ty.intern(TyKind::Array(t));
        let im = implicit();
        let of = |t| im.hooks_reached(&cx, t);
        assert!(Rc::ptr_eq(&of(a), &of(a)));
        assert!(Rc::ptr_eq(&of(t), &of(u)) && Rc::ptr_eq(&of(t), &of(list)));
        assert_eq!((&of(b)[..], &of(t)[..]), (&[DefId(9)][..], &[DefId(9)][..]));
        assert!(of(TyId(0)).is_empty());
    }

    /// What a type reaches is the same whatever was asked before: a walk that leaves out what it
    /// has seen (`X` after `A` in `[A, X]`, whose `B` the walk of `A` has entered) keeps nothing
    /// for a later question, at the top of the walk too.
    #[test]
    fn what_a_type_reaches_does_not_depend_on_the_types_asked_before() {
        let (mut cx, [a, b, x]) = program();
        let s = cx.ty.intern(TyKind::Str);
        let mut tys = vec![a, b, x];
        for t in [[a, x], [x, a], [b, x], [x, s], [a, s], [b, s]] {
            let t = cx.ty.intern(TyKind::Tuple(t.to_vec()));
            let nested = cx.ty.intern(TyKind::Tuple(vec![a, t]));
            tys.extend([t, nested, cx.ty.intern(TyKind::Map(t, x))]);
        }
        for &first in &tys {
            for &then in &tys {
                let im = implicit();
                im.reach(&cx, first);
                assert_eq!(
                    im.hooks_reached(&cx, then)[..],
                    [DefId(9)],
                    "{:?} after {:?}",
                    cx.ty.kind(then),
                    cx.ty.kind(first)
                );
            }
        }
    }
}
