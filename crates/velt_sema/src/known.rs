//! Prelude types the compiler knows by name: `Mutex<T>` (the lock-word struct behind
//! `new Mutex(x)` / `.with`), `JsonError` (thrown by `JSON.parse`), the dynamic JSON value
//! (`json::JsonValue`), `Map` (not JSON-serializable), the shared-state receiver shapes, and the
//! `Comparable<T>` interface behind ordering operators on generic params, the `Iterator<T, E>`
//! interface behind `for...of` over iterables, and the `Generator<T, E>` / `AsyncGenerator<T, E>`
//! classes generators create.

use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{self, AdtKind, DefId, IntTy, TyId, TyKind};
use crate::type_reach::Look;
use velt_common::std_hooks::Hook;
use velt_common::Span;

/// The method of the prelude's `Comparable<T>`; `a < b` on a bounded `T` calls it.
pub(crate) const COMPARE_TO: &str = "compareTo";

/// The prelude classes the checker asks for most (at every method call, every Copy check),
/// remembered by [`Ctx::prelude_class`] once found instead of looked up by name each time.
#[derive(Clone, Copy)]
pub(crate) enum PreludeClass {
    Generator,
    AsyncGenerator,
    Mutex,
    RwLock,
}

/// The defs of the [`PreludeClass`]es found so far.
#[derive(Clone, Default)]
pub(crate) struct PreludeClasses([std::cell::OnceCell<DefId>; 4]);

/// The interfaces a generator may be declared to return (`Generator<T, E>` implements them).
const SYNC_RESULTS: [&str; 4] = ["Iterator", "Iterable", "IterableIterator", "IteratorObject"];

/// The interfaces an async generator may be declared to return.
const ASYNC_RESULTS: [&str; 3] = ["AsyncIterator", "AsyncIterable", "AsyncIterableIterator"];

/// How many levels of fields, elements and payloads the searches for a resource look through: a
/// generic type that grows as it recurses (`class A<T> { next: A<T[]> }`) has no end.
pub(crate) const MAX_LEVELS: u32 = 32;

/// The internal error of a hook the compiler calls whose module is not loaded.
fn missing_hook(hook: &Hook) -> String {
    format!(
        "ICE: std's `{}` ({}) is not loaded, which the compiler calls",
        hook.item,
        hook.module()
    )
}

impl Ctx<'_> {
    /// `interface Comparable<T> { compareTo(other: T): i64 }` from the prelude.
    pub fn comparable_iface(&self) -> Option<DefId> {
        match self.prelude.get("Comparable") {
            Some(Item::Def(d)) if self.iface(*d).is_some() => Some(*d),
            _ => None,
        }
    }

    /// Reports `iface` named in an `extends` or `implements` at `span` if it is the prelude's
    /// `AtomicValue`, `Frozen` or `Numeric`, whose types only the compiler decides; whether it was.
    pub(crate) fn refuse_known_iface(&mut self, iface: DefId, span: velt_common::Span) -> bool {
        let note = if Some(iface) == self.prelude_iface("AtomicValue") {
            ("AtomicValue", "the compiler decides which types an `Atomic` holds: numbers, `bool`, `string` and `shared` values")
        } else if Some(iface) == self.prelude_iface("Frozen") {
            ("Frozen", "the compiler decides whose `shared` values are read in place: those nothing could change")
        } else if Some(iface) == self.prelude_iface("Numeric") {
            (
                "Numeric",
                "the compiler decides which types are numbers: the integer and float types",
            )
        } else {
            return false;
        };
        self.error(
            velt_common::Diagnostic::error(
                format!("`{}` cannot be extended or implemented", note.0),
                span,
            )
            .with_note(note.1),
        );
        true
    }

    /// An interface exported by the prelude under `name` (`Iterator`, `Iterable`).
    pub fn prelude_iface(&self, name: &str) -> Option<DefId> {
        match self.prelude.get(name) {
            Some(Item::Def(d)) if self.iface(*d).is_some() => Some(*d),
            _ => None,
        }
    }

    /// The std definition with qualified name `qualified` (`std/lang/hooks/any_text::anyText`, a
    /// compiler hook: `velt_common::std_hook!`), exported or not, if its module is loaded. An
    /// identifier the compiler writes may be spelled so ([`Self::lookup_item`]); no source can
    /// write one, so it names a hook in user code too, where `lang/` cannot be imported.
    pub fn std_def(&self, qualified: &str) -> Option<Item> {
        // `rsplit_once("::")`, without setting up a substring search for each lookup.
        let b = qualified.as_bytes();
        let at = (1..b.len())
            .rev()
            .find(|&i| b[i - 1] == b':' && b[i] == b':')?;
        let (module, item) = (&qualified[..at - 1], &qualified[at + 1..]);
        if !velt_common::std_modules::is_std(module) {
            return None;
        }
        let m = crate::collect::exports::std_module(self, module)?;
        self.scopes[m].items.get(item).copied()
    }

    /// The prelude's item `name`, or the compiler hook named so ([`Self::std_def`]).
    pub fn prelude_or_hook(&self, name: &str) -> Option<Item> {
        self.prelude
            .get(name)
            .copied()
            .or_else(|| self.std_def(name))
    }

    /// A function of the prelude named `name`, exported or not, or the compiler hook with
    /// qualified name `name` (`velt_common::std_hook!`, [`Ctx::std_def`]): the helpers and
    /// runtime functions the compiler calls itself (`body/expr/int32.rs`).
    pub fn prelude_fn(&self, name: &str) -> Option<DefId> {
        let found = match self.prelude.get(name) {
            Some(it) => Some(*it),
            None if name.contains("::") => self.std_def(name),
            None => (0..self.modules.len())
                .filter(|&m| {
                    self.scopes[m].is_std
                        && self.modules[m]
                            .path
                            .starts_with(velt_common::std_dir!(prelude))
                })
                .find_map(|m| self.scopes[m].items.get(name).copied()),
        };
        match found {
            Some(Item::Def(d)) if self.try_fn(d).is_some() => Some(d),
            _ => None,
        }
    }

    /// Does the program load std's definition `d`? In the app's stage of a check by units, whose
    /// unit of std holds every std module, not one of a module only that loads
    /// ([`crate::SourceModule::extra`]): a program that names no `Proxy` has none, unless the
    /// check expects views, where a whole-program check demands `Proxy`'s module
    /// (`object_view_demand::demand_proxy`) and so has it.
    pub(crate) fn loads_def(&self, d: DefId) -> bool {
        if self.units_stage != crate::units::Stage::App || d.0 >= self.unit_base {
            return true;
        }
        match self.unit_sums.places.get(d.0 as usize) {
            Some(&(_, m)) if m != crate::units::NO_MODULE => {
                let module = &self.modules[m as usize];
                !module.extra
                    || (crate::object_view_demand::proxy_module(&module.path)
                        && crate::object_view_demand::proxy_demanded(self))
            }
            _ => true,
        }
    }

    /// Does the program load std's class `name` ([`Self::prelude_adt`], [`Self::loads_def`])?
    pub(crate) fn loads_adt(&self, name: &str) -> bool {
        self.prelude_adt(name).is_some_and(|d| self.loads_def(d))
    }

    /// Does the program load std's function `name` ([`Self::prelude_fn`], [`Self::loads_def`])?
    pub(crate) fn loads_fn(&self, name: &str) -> bool {
        self.prelude_fn(name).is_some_and(|d| self.loads_def(d))
    }

    /// The function of table row `hook` (velt_common `std_hooks`) a call sema writes calls, its
    /// module demanded where the check can load: `None` where it cannot be had. A check with a
    /// loader that lacks it reports an internal error (#2197: a hook the compiler calls is always
    /// there); only a check without one (the editor's, `velt check --perf`) does without it, and
    /// the caller then leaves the construct as it was written.
    pub(crate) fn hook_fn(&mut self, hook: &'static Hook, span: Span) -> Option<DefId> {
        let qualified = hook.qualified();
        if self.loads.is_some() && self.std_def(&qualified).is_none() {
            self.demand_std(&hook.module());
        }
        match self.std_def(&qualified) {
            Some(Item::Def(d)) if self.try_fn(d).is_some() => Some(d),
            _ => {
                // A refused demand throws this check away: the next has the module up front.
                if self.loads.is_some()
                    && !self.load_refused()
                    && !self.missing_hooks.contains(&hook.name)
                {
                    self.missing_hooks.push(hook.name);
                    self.error(velt_common::Diagnostic::error(missing_hook(hook), span));
                }
                None
            }
        }
    }

    /// Reports the hooks [`Self::hook_fn`] did not find whose error was dropped with a try that
    /// failed for it (`body::recheck::Mark::rollback`): the check went on without the hook, and
    /// the program would do something else than it says (#5593).
    pub(crate) fn report_missing_hooks(&mut self) {
        for name in self.missing_hooks.clone() {
            let hook = velt_common::std_hooks::HOOKS
                .iter()
                .find(|h| h.name == name);
            let Some(msg) = hook.map(missing_hook) else {
                continue;
            };
            if !self.diags.iter().any(|d| d.message == msg) {
                self.error(velt_common::Diagnostic::error(msg, Span::DUMMY));
            }
        }
    }

    /// Does the private field `private_to`/`name` hold data that JSON may skip? Only the
    /// prelude `Error`'s `#name` and `#named` (behind `e.name`) and `#extras` (behind `e.stack` and
    /// `e.cause`), and `AggregateError`'s `#errors`: they are no runtime handles, so error classes
    /// keep their JSON form (written without them, as Node leaves out a `name` from the prototype
    /// and the non-enumerable `stack`, `cause` and `errors`; decoded with their defaults).
    pub(crate) fn plain_private(&self, private_to: Option<DefId>, name: &str) -> bool {
        let class = match name {
            "#name" | "#named" | "#extras" => "Error",
            "#errors" => "AggregateError",
            _ => return false,
        };
        private_to.is_some() && private_to == self.prelude_adt(class)
    }

    /// An ADT exported by the prelude under `name`, or the compiler hook class with qualified
    /// name `name` (`velt_common::std_hook!`).
    pub fn prelude_adt(&self, name: &str) -> Option<DefId> {
        let found = match self.prelude.get(name) {
            Some(it) => Some(*it),
            None => self.std_def(name),
        };
        match found.as_ref() {
            Some(Item::Def(d)) if self.adt(*d).is_some() => Some(*d),
            _ => None,
        }
    }

    /// Is `t` an iterator result whose finished member has no `value`, `{ value: T; done: false }
    /// | { done: true }` (an object union of that shape; the prelude's `IteratorResult<T>` has
    /// the `value` in both)? Its `value` can be read without narrowing
    /// (`body/expr/discriminated.rs`).
    pub fn is_iterator_result(&mut self, t: TyId) -> bool {
        let Some(ms) = self.union_members(t) else {
            return false;
        };
        let mut shapes: Vec<(usize, bool)> = vec![];
        for m in ms {
            let n = match self.ty.kind(m) {
                TyKind::Adt(d, _) => self.adt(*d).map(|a| a.fields.len()),
                _ => None,
            };
            let done = self.field_of(m, "done").map(|(_, f)| self.lit_value(f));
            match (n, done) {
                (Some(n), Some(Some(hir::LitValue::Bool(b)))) => shapes.push((n, b)),
                _ => return false,
            }
        }
        shapes.sort();
        shapes == [(1, true), (2, false)]
    }

    /// The methods of std/channel's `Channel<T>` that hand their value to another task (`send`,
    /// `trySend`), by def: a user type of the same name, or another std type's `send`, is no
    /// channel.
    pub fn channel_sends(&self) -> Vec<DefId> {
        let module = self
            .modules
            .iter()
            .position(|m| m.is_std && m.path == velt_common::std_module!(sync_channel));
        let channel = match module.and_then(|m| self.scopes[m].items.get("Channel")) {
            Some(Item::Def(d)) => *d,
            _ => return vec![],
        };
        let Some(a) = self.adt(channel) else {
            return vec![];
        };
        ["send", "trySend"]
            .iter()
            .filter_map(|n| a.methods.get(*n).map(|m| m.def))
            .collect()
    }

    /// [`Self::prelude_adt`] of `c`, kept once found: a prelude class's def never changes, and
    /// one not loaded yet is looked up again.
    fn prelude_class(&self, c: PreludeClass) -> Option<DefId> {
        let cell = &self.prelude_classes.0[c as usize];
        if let Some(d) = cell.get() {
            return Some(*d);
        }
        let name = match c {
            PreludeClass::Generator => "Generator",
            PreludeClass::AsyncGenerator => "AsyncGenerator",
            PreludeClass::Mutex => "Mutex",
            PreludeClass::RwLock => "RwLock",
        };
        let d = self.prelude_adt(name)?;
        Some(*cell.get_or_init(|| d))
    }

    /// The prelude's `Generator<T, E>` class: what calling a generator creates.
    pub fn generator_class(&self) -> Option<DefId> {
        self.prelude_class(PreludeClass::Generator)
    }

    /// The prelude's `AsyncGenerator<T, E>` class: what calling an async generator creates.
    pub fn async_generator_class(&self) -> Option<DefId> {
        self.prelude_class(PreludeClass::AsyncGenerator)
    }

    /// Is `d` the prelude's `Generator` or `AsyncGenerator` class?
    pub fn is_generator_class(&self, d: DefId) -> bool {
        Some(d) == self.generator_class() || Some(d) == self.async_generator_class()
    }

    /// Is `d` one of the interfaces that generators implement (`Iterable<T, E>`,
    /// `AsyncIterator<T, E>`)?
    pub(crate) fn is_iteration(&self, d: DefId) -> bool {
        let named = |n: &&str| self.prelude_iface(n) == Some(d);
        SYNC_RESULTS.iter().any(named) || ASYNC_RESULTS.iter().any(named)
    }

    /// The types [`Self::is_iteration`] and [`Self::is_generator_class`] name.
    pub(crate) fn iterator_defs(&self) -> Vec<DefId> {
        (SYNC_RESULTS.iter().chain(&ASYNC_RESULTS))
            .filter_map(|n| self.prelude_iface(n))
            .chain(self.generator_class())
            .chain(self.async_generator_class())
            .collect()
    }

    /// `(def, [T, E])` when `t` is a type a generator may be declared to return:
    /// `Generator<T, E>` or one of the interfaces it implements ([`SYNC_RESULTS`]), or for an
    /// async generator `AsyncGenerator<T, E>` or one of [`ASYNC_RESULTS`].
    pub fn generator_result(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        self.generator_result_kind(t).map(|(d, args, _)| (d, args))
    }

    /// [`generator_result`](Self::generator_result), and whether it is an async one.
    pub fn generator_result_kind(&self, t: TyId) -> Option<(DefId, Vec<TyId>, bool)> {
        let iface = |name: &str, d: &DefId| Some(*d) == self.prelude_iface(name);
        match self.ty.kind(t) {
            TyKind::Adt(d, args) if Some(*d) == self.generator_class() => {
                Some((*d, args.clone(), false))
            }
            TyKind::Adt(d, args) if Some(*d) == self.async_generator_class() => {
                Some((*d, args.clone(), true))
            }
            TyKind::Dyn(d, args) if SYNC_RESULTS.iter().any(|n| iface(n, d)) => {
                Some((*d, args.clone(), false))
            }
            TyKind::Dyn(d, args) if ASYNC_RESULTS.iter().any(|n| iface(n, d)) => {
                Some((*d, args.clone(), true))
            }
            _ => None,
        }
    }

    /// `T` when `t` is an `Iterable<T, E>` value: what an array literal written where one is
    /// expected holds (`sum([1.5, 2])` with `sum(xs: Iterable<f64>)`).
    pub fn iterable_elem(&self, t: TyId) -> Option<TyId> {
        match self.ty.kind(t) {
            TyKind::Dyn(d, args) if Some(*d) == self.prelude_iface("Iterable") => {
                args.first().copied()
            }
            _ => None,
        }
    }

    /// Can a `shared<T>` of `t` be read like a `T` (#36, `Intrinsic::SharedRead`)? Not when
    /// `t` holds what a reader could change or must not copy (a `Mutex`, a weak map or ref, a
    /// promise), or what the compiler cannot see into (a function or interface value, a type
    /// parameter, a class with subclasses, whose objects may have more fields), nor when it
    /// holds a type with a `clone()` of its own: copying what a read gets would run it on the
    /// objects other threads read, as a side effect of reading. A `shared` inside is fine: it
    /// counts atomically. The type parameters `frozen` (bounded by `Frozen` where the type is
    /// read: `Ctx::frozen_readable_under`) are readable.
    pub(crate) fn frozen_readable_in(
        &mut self,
        t: TyId,
        frozen: &[u32],
        seen: &mut rustc_hash::FxHashSet<TyId>,
    ) -> bool {
        if !seen.insert(t) {
            return true;
        }
        // `any` / `unknown` may hold anything at run time.
        if self.dynamic(t).is_some() {
            return false;
        }
        let parts: Vec<TyId> = match self.ty.kind(t).clone() {
            TyKind::Shared(_) => return true,
            // `T extends Frozen` in the body being checked: whatever it is, it is readable.
            TyKind::Param(p) => return frozen.contains(&p),
            TyKind::Dyn(..) | TyKind::FnPtr { .. } | TyKind::Promise(..) => return false,
            TyKind::Adt(d, _)
                if Some(d) == self.mutex_ty()
                    || Some(d) == self.rwlock_ty()
                    || self.is_weak_class(d) =>
            {
                return false
            }
            TyKind::Adt(d, _) if self.has_subclass(d) || self.own_clone(d).is_some() => {
                return false
            }
            // A growing type: the walk stops and `crate::expansive_types` reports it
            // (`ObjectState::expansive_cut`). A deep type that is not one is walked to its end.
            TyKind::Adt(d, args) if self.grows_without_end(d, &args) => {
                self.objects.expansive_cut = Some(d);
                return true;
            }
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    DefInfo::Enum(e) => e
                        .variants
                        .iter()
                        .flat_map(|v| v.payload.iter().copied())
                        .collect(),
                    _ => vec![],
                };
                tys.into_iter().map(|f| self.subst(f, &args)).collect()
            }
            k => crate::types::contents(&k),
        };
        parts
            .into_iter()
            .all(|p| self.frozen_readable_in(p, frozen, seen))
    }

    /// Does some class extend class `d`? Looked for among the object type defs (`adt_defs`): a
    /// class with no subclass went through every def at each question.
    pub(crate) fn has_subclass(&self, d: DefId) -> bool {
        let is_class = |s: DefId| self.adt(s).is_some_and(|a| a.kind == AdtKind::Class);
        is_class(d)
            && (self.adt_defs().iter()).any(|&s| s != d && is_class(s) && self.class_extends(s, d))
    }

    /// Does a value of type `t` hold a function value (in a field, element or payload)?
    /// Interface and `shared` values are not looked into.
    pub fn holds_fn(&mut self, t: TyId) -> bool {
        self.holds_fn_in(t, &mut rustc_hash::FxHashSet::default())
    }

    fn holds_fn_in(&mut self, t: TyId, seen: &mut rustc_hash::FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        let parts: Vec<TyId> = match self.ty.kind(t).clone() {
            TyKind::FnPtr { .. } | TyKind::Closure(_) => return true,
            TyKind::Shared(_) | TyKind::Dyn(..) => return false,
            // A growing type: the walk stops and `crate::expansive_types` reports it
            // (`ObjectState::expansive_cut`). A deep type that is not one is walked to its end.
            TyKind::Adt(d, args) if self.grows_without_end(d, &args) => {
                self.objects.expansive_cut = Some(d);
                return false;
            }
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    DefInfo::Enum(e) => e
                        .variants
                        .iter()
                        .flat_map(|v| v.payload.iter().copied())
                        .collect(),
                    _ => vec![],
                };
                tys.into_iter().map(|f| self.subst(f, &args)).collect()
            }
            k => crate::types::contents(&k),
        };
        parts.into_iter().any(|p| self.holds_fn_in(p, seen))
    }

    /// Does a value of type `t` hold a generator object (`Generator`, `AsyncGenerator`; in a
    /// field, element or payload)? Its suspended state cannot be copied, so such values cannot
    /// be cloned or passed to another task. Interface values are not looked into.
    pub fn holds_generator(&mut self, t: TyId) -> bool {
        self.holds_generator_in(t, &mut rustc_hash::FxHashSet::default())
    }

    fn holds_generator_in(&mut self, t: TyId, seen: &mut rustc_hash::FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        let parts: Vec<TyId> = match self.ty.kind(t).clone() {
            TyKind::Adt(d, _) if self.is_generator_class(d) => return true,
            TyKind::Shared(_) | TyKind::FnPtr { .. } | TyKind::Dyn(..) => return false,
            // A growing type: the walk stops and `crate::expansive_types` reports it
            // (`ObjectState::expansive_cut`). A deep type that is not one is walked to its end.
            TyKind::Adt(d, args) if self.grows_without_end(d, &args) => {
                self.objects.expansive_cut = Some(d);
                return false;
            }
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    DefInfo::Enum(e) => e
                        .variants
                        .iter()
                        .flat_map(|v| v.payload.iter().copied())
                        .collect(),
                    _ => vec![],
                };
                tys.into_iter().map(|f| self.subst(f, &args)).collect()
            }
            k => crate::types::contents(&k),
        };
        parts.into_iter().any(|p| self.holds_generator_in(p, seen))
    }

    /// Generator result type `t` with `e` as its error type argument.
    pub fn with_generator_error(&mut self, t: TyId, e: TyId) -> TyId {
        let Some((d, mut args)) = self.generator_result(t) else {
            return t;
        };
        if args.len() < 2 {
            return t;
        }
        args[1] = e;
        match self.ty.kind(t) {
            TyKind::Dyn(..) => self.ty.intern(TyKind::Dyn(d, args)),
            _ => self.ty.intern(TyKind::Adt(d, args)),
        }
    }

    /// `Generator<t, e, n>`: `n` is the type of `next(value)`'s argument (`never`: none).
    pub fn generator_ty_next(&mut self, t: TyId, e: TyId, n: TyId) -> TyId {
        match self.generator_class() {
            Some(d) => self.ty.intern(TyKind::Adt(d, vec![t, e, n])),
            None => self.ty.error,
        }
    }

    /// The type arguments of class `d` as diagnostics show them: a `Generator<T, E, never>` is
    /// `Generator<T, E>`.
    pub(crate) fn shown_args<'a>(&self, d: DefId, args: &'a [TyId]) -> &'a [TyId] {
        match args {
            [_, _, n] if Some(d) == self.generator_class() && *n == self.ty.never => &args[..2],
            _ => args,
        }
    }

    /// Are `a` and `b` `Generator<T, E, N>` types that differ only in `N`, one of them `never`?
    pub(crate) fn generator_next_differs(&self, a: TyId, b: TyId) -> bool {
        match (self.ty.kind(a), self.ty.kind(b)) {
            (TyKind::Adt(da, x), TyKind::Adt(db, y))
                if da == db && Some(*da) == self.generator_class() && x.len() == 3 =>
            {
                x[..2] == y[..2] && (x[2] == self.ty.never || y[2] == self.ty.never)
            }
            _ => false,
        }
    }

    /// The `next(value)` type `N` of a `Generator<T, E, N>` value type (`never`: none, also
    /// for any other type).
    pub fn generator_next_ty(&self, t: TyId) -> TyId {
        match self.ty.kind(t) {
            TyKind::Adt(d, args) if Some(*d) == self.generator_class() && args.len() == 3 => {
                args[2]
            }
            _ => self.ty.never,
        }
    }

    /// `AsyncGenerator<t, e>`.
    pub fn async_generator_ty(&mut self, t: TyId, e: TyId) -> TyId {
        match self.async_generator_class() {
            Some(d) => self.ty.intern(TyKind::Adt(d, vec![t, e])),
            None => self.ty.error,
        }
    }

    /// `struct Mutex<T> { lock: u64; value: T }` from the prelude.
    pub fn mutex_ty(&self) -> Option<DefId> {
        self.prelude_class(PreludeClass::Mutex)
    }

    /// `struct RwLock<T> { lock: u64; value: T }` from the prelude.
    pub fn rwlock_ty(&self) -> Option<DefId> {
        self.prelude_class(PreludeClass::RwLock)
    }

    /// `struct Atomic<T> { v: T }` from the prelude (docs/internals/design/atomics.md).
    pub fn atomic_ty(&self) -> Option<DefId> {
        self.prelude_adt("Atomic")
    }

    /// `struct ThreadLocal<T> { init: T }` from the prelude.
    pub fn thread_local_ty(&self) -> Option<DefId> {
        self.prelude_adt("ThreadLocal")
    }

    /// `T` of a `ThreadLocal<T>`.
    pub fn thread_local_value(&self, t: TyId) -> Option<TyId> {
        match self.ty.kind(t) {
            TyKind::Adt(d, args) if Some(*d) == self.thread_local_ty() => args.first().copied(),
            _ => None,
        }
    }

    /// Does a deep copy of a value of `t` copy an `Atomic` (in the value, its arrays, payloads
    /// or the objects it holds; not behind a `shared`, nor in a function, interface or `any`
    /// value)?
    pub fn holds_atomic(&mut self, t: TyId) -> bool {
        self.holds_atomic_in(t, &mut rustc_hash::FxHashSet::default())
    }

    fn holds_atomic_in(&mut self, t: TyId, seen: &mut rustc_hash::FxHashSet<TyId>) -> bool {
        if !seen.insert(t) || self.dynamic(t).is_some() {
            return false;
        }
        let parts: Vec<TyId> = match self.ty.kind(t).clone() {
            TyKind::Shared(_)
            | TyKind::Dyn(..)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_)
            | TyKind::Param(_) => return false,
            TyKind::Adt(d, _) if Some(d) == self.atomic_ty() => return true,
            // A growing type: the walk stops and `crate::expansive_types` reports it
            // (`ObjectState::expansive_cut`). A deep type that is not one is walked to its end.
            TyKind::Adt(d, args) if self.grows_without_end(d, &args) => {
                self.objects.expansive_cut = Some(d);
                return false;
            }
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    DefInfo::Enum(e) => e
                        .variants
                        .iter()
                        .flat_map(|v| v.payload.iter().copied())
                        .collect(),
                    _ => vec![],
                };
                tys.into_iter().map(|f| self.subst(f, &args)).collect()
            }
            k => crate::types::contents(&k),
        };
        parts.into_iter().any(|p| self.holds_atomic_in(p, seen))
    }

    /// Is `t` a reference an `Atomic` word holds: `shared<U>`, `shared<U> | null` or `string`
    /// (atomics.md "References")?
    pub fn atomic_ref(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Shared(_) | TyKind::Str => true,
            TyKind::Option(inner, _) => matches!(self.ty.kind(*inner), TyKind::Shared(_)),
            _ => false,
        }
    }

    /// `T` of an `Atomic<T>`.
    pub fn atomic_value(&self, t: TyId) -> Option<TyId> {
        match self.ty.kind(t) {
            TyKind::Adt(d, args) if Some(*d) == self.atomic_ty() => args.first().copied(),
            _ => None,
        }
    }

    /// `T` of a `Mutex<T>` or `RwLock<T>` receiver, or a `shared` one: a lock word and a value,
    /// reached only through the lock.
    pub fn mutex_value(&self, t: TyId) -> Option<TyId> {
        let m = match self.ty.kind(t) {
            TyKind::Shared(inner) => *inner,
            _ => t,
        };
        match self.ty.kind(m) {
            TyKind::Adt(d, args) if Some(*d) == self.mutex_ty() || Some(*d) == self.rwlock_ty() => {
                args.first().copied()
            }
            _ => None,
        }
    }

    /// Is `t` an `RwLock<T>` or `shared<RwLock<T>>`?
    pub fn is_rwlock(&self, t: TyId) -> bool {
        let m = match self.ty.kind(t) {
            TyKind::Shared(inner) => *inner,
            _ => t,
        };
        matches!(self.ty.kind(m), TyKind::Adt(d, _) if Some(*d) == self.rwlock_ty())
    }

    /// The integer type of a `shared<int>` receiver whose atomics the runtime provides (64-bit).
    pub fn atomic_int(&self, t: TyId) -> Option<TyId> {
        let TyKind::Shared(inner) = self.ty.kind(t) else {
            return None;
        };
        match self.ty.kind(*inner) {
            TyKind::Int(IntTy::I64 | IntTy::U64 | IntTy::ISize | IntTy::USize) => Some(*inner),
            _ => None,
        }
    }

    /// Does a value of type `t` own a value with a `[Symbol.dispose]` drop hook or a promise (directly, or
    /// in a field, element or payload)? The compiler-generated deep `clone()` would copy such a
    /// resource handle (or the pointer to a future, which runs and is freed once) instead of
    /// duplicating the resource, so it is not available for these types.
    pub fn owns_resource(&mut self, t: TyId) -> bool {
        let mut look = |cx: &mut Self, t: TyId| match cx.ty.kind(t).clone() {
            // A shared value's clone only bumps the reference count.
            TyKind::Shared(_) => Look::Stop,
            TyKind::Promise(..) => Look::Found,
            // A function value owns its captures, not its parameter or result types.
            TyKind::FnPtr { .. } => Look::Stop,
            TyKind::Adt(d, _) if matches!(&cx.info[d.0 as usize], DefInfo::Adt(a) if a.has_dispose) => {
                Look::Found
            }
            k => Look::Parts(cx.parts_of(k)),
        };
        self.find_within(t, MAX_LEVELS, &mut look).is_some()
    }

    /// The field types of an object type of kind `k`, the payload types of an enum, the element
    /// types of any other type.
    pub(crate) fn parts_of(&mut self, k: TyKind) -> Vec<TyId> {
        let TyKind::Adt(d, args) = k else {
            return crate::types::contents(&k);
        };
        let tys: Vec<TyId> = match &self.info[d.0 as usize] {
            DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
            DefInfo::Enum(e) => e
                .variants
                .iter()
                .flat_map(|v| v.payload.iter().copied())
                .collect(),
            _ => vec![],
        };
        tys.into_iter().map(|f| self.subst(f, &args)).collect()
    }

    /// Does a value of type `t` own a resource that no deep copy can duplicate: a value with a
    /// `[Symbol.dispose]` drop hook whose type has no `clone()` of its own ([`own_clone`]), or
    /// a promise (directly, or in a field, element or payload)? A deep copy (`x.clone()`, a
    /// copy for another task) calls a resource type's own `clone()`.
    ///
    /// [`own_clone`]: Self::own_clone
    pub fn owns_uncopyable(&mut self, t: TyId) -> bool {
        self.uncopyable_part(t).is_some()
    }

    /// The part of `t` that makes it [`owns_uncopyable`](Self::owns_uncopyable): the resource
    /// type without `clone()`, or the promise type (`t` itself, or a field, element or payload).
    pub fn uncopyable_part(&mut self, t: TyId) -> Option<TyId> {
        let mut look = |cx: &mut Self, t: TyId| match cx.ty.kind(t).clone() {
            // A promise is copied by sharing it (#212).
            TyKind::Shared(_) | TyKind::FnPtr { .. } | TyKind::Promise(..) => Look::Stop,
            TyKind::Adt(d, _) if cx.own_clone(d).is_some() => Look::Stop,
            TyKind::Adt(d, _) if matches!(&cx.info[d.0 as usize], DefInfo::Adt(a) if a.has_dispose) => {
                Look::Found
            }
            k => Look::Parts(cx.parts_of(k)),
        };
        self.find_within(t, MAX_LEVELS, &mut look)
    }

    /// Why a `t` cannot be deep-copied, for a diagnostic: "`Conn` owns a resource
    /// (`[Symbol.dispose]`) and has no `clone()`", or "`Pair` holds a `Conn`, which …".
    pub fn uncopyable_why(&mut self, t: TyId) -> String {
        let tn = self.display(t);
        let part = self.uncopyable_part(t).unwrap_or(t);
        let resource = "owns a resource (`[Symbol.dispose]`) and has no `clone()`";
        match part == t {
            true => format!("`{tn}` {resource}"),
            false => {
                let pn = self.display(part);
                format!("`{tn}` holds a `{pn}`, which {resource}")
            }
        }
    }

    /// The class's own `clone()` method: declared on class `d` itself, without parameters,
    /// neither async nor throwing, returning the class. Deep copies call it when the class owns
    /// a resource (velt_vir `Cx::own_clone` finds the same method; a class without a resource
    /// is copied field by field, and needs no `clone()` here either).
    pub fn own_clone(&self, d: DefId) -> Option<DefId> {
        let DefInfo::Adt(a) = &self.info[d.0 as usize] else {
            return None;
        };
        if a.kind != hir::AdtKind::Class {
            return None;
        }
        let m = a.methods.get("clone").filter(|m| !m.is_static)?;
        let f = self.try_fn(m.def)?;
        let returns_self = matches!(self.ty.kind(f.ret), TyKind::Adt(r, _) if *r == d);
        // The type counts, not that there is a clause: `throws never` throws nothing, and a check
        // that knows std's functions without their bodies writes what each throws there, `never`
        // too (`std_known`). Without one, as the app's passes raised it, for a finished unit's
        // (`units::raised`).
        let throws = match f.declared_throws {
            Some(clause) => clause.ty,
            None => self.fn_throws(m.def),
        };
        let throws = throws.is_some_and(|e| !matches!(self.ty.kind(e), TyKind::Never));
        (f.owner == Some(d) && f.params.is_empty() && !f.is_async && !throws && returns_self)
            .then_some(m.def)
    }

    /// The dynamic JSON value class: the prelude's `JsonValue` itself, not a user class of the
    /// same name (that one is an ordinary class to JSON).
    pub fn is_json_value(&self, d: DefId) -> bool {
        self.prelude_adt("JsonValue") == Some(d)
    }
}
