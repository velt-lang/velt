//! Parameter attributes of user functions (vir.rs invariant 9), derived from each param's
//! `PassMode` and relying on sema's exclusivity rule (https://veltlang.com/docs/reference/memory/ "Exclusive
//! access"): during a call, memory reachable through a `BorrowMut` param is reachable through
//! no other param, and `Borrow` params never alias a `BorrowMut` or `Owned` one.
//!
//! - `BorrowMut` (inferred modified) aggregate or class object → `noalias`, except for strings,
//!   counted types and types borrowed inside counted objects (semantics stage 2: other
//!   references may reach the value, `Cx::unique_refs`);
//! - `Borrow` aggregate or class object → `readonly` (again only for unique types), unless the
//!   value holds a `Mutex` inline
//!   (`m.with(...)` writes its lock word through a shared borrow) or the body writes the param
//!   (`LocalDef::mutable`: closure params, params handed to function values), or the function
//!   may run code of the program not known where it is called (`Program::runs_code`: `${q}` of
//!   a `q: T`, loose `==`, `JSON.stringify`, `console.log`, a call of a function value) and the
//!   value is or holds inline an object such code may write (`Program::code_written`,
//!   [`Cx::code_may_write`]): a `toString` may write its `this`, or an object below it, and a
//!   function value its params, while sema infers the param unchanged (#4475, #4580). Not
//!   `noalias`: two `Borrow` params may point to the same value;
//! - the same `Borrow` params → `frozen` also when the value holds an `Atomic` (but no `Mutex`
//!   or `RwLock`): nothing writes the object during the call but `Atomic` methods, which change
//!   only the atomic's word, so `velt_opt` reads the other fields once (`frozen` pass), even
//!   around atomic operations, fences and calls (docs/internals/design/atomics.md);
//! - neither `noalias` nor `frozen` for a type whose values module state can reach
//!   ([`Cx::unfreeze_module_reach`]), see below;
//! - the out-pointer of an aggregate / `Result` return → `noalias` (always a fresh caller temp);
//! - every pointer to a value → `nonnull` + `dereferenceable(size)`;
//! - a poll function's frame → `nonnull` + `dereferenceable(frame size)` ([`Cx::poll_param_attrs`]).
//!
//! **Class objects** (every class-typed param, not only `this`; FINDINGS 8.1). A class value
//! is the pointer to its object, and the attributes describe the object's own bytes (its
//! fields; objects it points to are other memory). An object has exactly one owner (language
//! §9.1), so a second pointer to it exists only as a borrow the call site can see: the same
//! variable twice, an overlapping place (`a` / `a.child`), a `for...of` binding, a capture, or
//! a binding of an array element (`const x = xs[i]`, an alias of `xs`). Sema's exclusivity
//! check rejects each of these when the callee may modify the object, function values and
//! virtual / interface calls included (unknown callees count as modifying), and no function
//! can return a reference into its arguments (moving out of a field or element is an error).
//! So during the call, the object behind a `BorrowMut` param is reached through that param
//! only (`noalias`), and nothing writes the object behind a `Borrow` param (`readonly`). This
//! is the argument that already covered `this`. With shared references (semantics stage 2) it
//! holds exactly for the classes the program never shares: counted ones (and values borrowed
//! inside counted objects) get neither attribute (`Cx::unique_refs`).
//!
//! **Module state** is the exception the call site cannot see: a module-level `const` / `let`,
//! a `static` field or an imported module's variable (each a module state slot) may hold the
//! argument, and any function the call reaches may write it through that variable
//! (`cfg.limit = 10` while `count(cfg)` reads `c.limit`). `readonly` still holds (it promises
//! only that the callee writes nothing through the param itself), but `noalias` and `frozen`
//! do not. So once a lowering pass is complete, every param that got one of them and whose
//! type a value in module state can be or contain (through fields, elements, other classes of
//! its hierarchy, and what interface and function values in it may hold) loses both. A
//! program without module state, or whose module state holds only numbers and strings, keeps
//! them all.
//!
//! A `Copy` aggregate the body does not modify is `readonly` too (a modified one is copied on
//! entry). `Owned` / `Copy` aggregates get no `noalias`: calls through the borrow ABI (thunks, vtables)
//! may hand the callee the caller's own value instead of a copy.

use rustc_hash::FxHashSet;

mod lent;
pub(super) use lent::lent_args;

use velt_sema::hir::{self, AdtKind, PassMode, TyId, TyKind};

use super::Cx;
use crate::vir::{AggId, ParamAttrs, Ty};

/// What a param's VIR value points to.
#[derive(Clone, Copy, Debug)]
pub(super) enum PtrParam {
    /// A value of this VIR type (aggregates, params passed by pointer).
    Value(Ty),
    /// A class-typed param (`this` or any other): the object.
    Object,
    /// Not a pointer to a value.
    NotPtr,
}

impl Cx<'_> {
    /// Attributes of a param of concrete type `ty` passed with `mode` (`None`: the callee may
    /// write through it whatever its mode, as `Mutex.with` callbacks do). `written`: the
    /// body writes the param (`LocalDef::mutable`), so even a borrowed one is not read-only.
    pub(super) fn param_attrs(
        &mut self,
        mode: Option<PassMode>,
        ty: TyId,
        shape: PtrParam,
        written: bool,
    ) -> ParamAttrs {
        // A placeholder (shape/): only what holds for every type of the shape.
        if self.is_ph(ty) {
            let size = match shape {
                PtrParam::Value(t) => self.size_align(t).0,
                PtrParam::Object => 0,
                PtrParam::NotPtr => return ParamAttrs::default(),
            };
            return ParamAttrs {
                nonnull: true,
                dereferenceable: u64::from(size),
                ..ParamAttrs::default()
            };
        }
        let size = match shape {
            PtrParam::Value(t) => self.size_align(t).0,
            PtrParam::Object => {
                let obj = self.obj_agg(ty);
                self.aggs[obj.0 as usize].size
            }
            PtrParam::NotPtr => return ParamAttrs::default(),
        };
        let mut attrs = ParamAttrs {
            nonnull: true,
            dereferenceable: u64::from(size),
            ..ParamAttrs::default()
        };
        match mode {
            // With noalias LLVM can keep all three string words across memcpy and write them
            // back afterwards. Updating the length first lets appendBytes tail-call memcpy.
            Some(PassMode::BorrowMut) => {
                attrs.noalias = !matches!(self.kind(ty), TyKind::Str) && self.unique_refs(ty);
            }
            // A counted object may be written through a share of the param (`const o = p;
            // o.x = 1`), a pointer derived from it: not read-only then.
            // A shaped record turns into a plain one in place (`recordUnshape`) behind any
            // borrow of it, a read of the whole record included: neither read-only nor frozen.
            Some(PassMode::Borrow) => {
                let unchanged = !written && self.unique_refs(ty) && !self.record_shaped(ty);
                attrs.readonly = unchanged && !self.holds_mutex(ty, 0, true);
                attrs.frozen = unchanged && !self.holds_mutex(ty, 0, false);
            }
            // The callee never writes a `Copy` aggregate through its pointer: one the body
            // modifies is copied first (abi.rs `copy_modified_param`).
            Some(PassMode::Copy) => {
                attrs.readonly = !written && !self.holds_mutex(ty, 0, true);
            }
            _ => {}
        }
        attrs
    }

    /// Attributes of a poll function's `(state, cx)` params: the frame is a whole state of
    /// layout `state` (boxed or embedded in its parent's), never null. Not `noalias` here:
    /// pointers into the frame may outlive one poll (a child keeping its result buffer in a
    /// runtime future), so `velt_opt` adds it only where no frame address leaves the function.
    pub(super) fn poll_param_attrs(&self, state: AggId) -> Vec<ParamAttrs> {
        let frame = ParamAttrs {
            nonnull: true,
            dereferenceable: u64::from(self.aggs[state.0 as usize].size),
            ..ParamAttrs::default()
        };
        vec![frame, ParamAttrs::default()]
    }

    /// Attributes of the out-pointer of an aggregate return of type `ty` (VIR type).
    pub(super) fn out_ptr_attrs(&self, ty: Ty) -> ParamAttrs {
        ParamAttrs {
            noalias: true,
            nonnull: true,
            dereferenceable: u64::from(self.size_align(ty).0),
            readonly: false,
            frozen: false,
        }
    }

    /// The attributes of a generated function whose last of `params` params is the out-pointer of a result of
    /// type `out`. Only for a program run at once: `velt dev` tells by the size of what it points to whether the
    /// function may throw (velt_codegen_cl `dev/facts.rs`), and nothing else asks.
    pub(super) fn sized_out(&self, params: usize, out: Option<Ty>) -> Vec<ParamAttrs> {
        let Some(out) = out.filter(|_| self.jit) else {
            return vec![];
        };
        let mut attrs = vec![ParamAttrs::default(); params];
        attrs[params - 1] = self.out_ptr_attrs(out);
        attrs
    }

    /// Does a value of `ty` (a class: its object) contain a `Mutex` or an `Atomic` (which a
    /// borrowed param's method changes, docs/internals/design/atomics.md) in its own memory? Values
    /// behind pointers (arrays, other objects, `shared`) don't count: writes to them are not
    /// writes through the param. `atomic` false: only a `Mutex` or `RwLock` counts. `depth`
    /// guards against pathological nesting.
    /// Answers are kept by type, depth and `atomic` (`Cx::mutex_memo`): a type made of the same
    /// part many times (`[X, X, X]` of `[X, X, X]`…) would ask again per path (#4906).
    pub(super) fn holds_mutex(&mut self, ty: TyId, depth: u32, atomic: bool) -> bool {
        super::record::answer("holds_mutex", (ty, depth, atomic), |_| {
            self.find_holds_mutex(ty, depth, atomic)
        })
    }

    fn find_holds_mutex(&mut self, ty: TyId, depth: u32, atomic: bool) -> bool {
        if let Some(&held) = self.mutex_memo.get(&(ty, depth, atomic)) {
            return held;
        }
        let held = self.holds_mutex_walk(ty, depth, atomic);
        self.mutex_memo.insert((ty, depth, atomic), held);
        held
    }

    fn holds_mutex_walk(&mut self, ty: TyId, depth: u32, atomic: bool) -> bool {
        if depth > 32 {
            return true;
        }
        if let TyKind::Adt(d, _) = self.kind(ty) {
            if let hir::Def::Adt(a) = self.hir.def(d) {
                let name = self.type_name(ty);
                if a.kind != AdtKind::Class
                    && (matches!(name.as_str(), "Mutex" | "RwLock") || atomic && name == "Atomic")
                {
                    return true;
                }
                if a.kind == AdtKind::Class && depth > 0 {
                    return false;
                }
            }
        }
        self.part_types(ty)
            .into_iter()
            .any(|p| self.holds_mutex(p, depth + 1, atomic))
    }

    /// May code of the program not known where it runs (a hook, a function value; sema's
    /// `Program::code_written`) write the bytes a param of type `ty` points to: is `ty` a class
    /// or struct whose objects such code may write (its own or one it reaches), an array or tuple
    /// where it may write one (`Program::code_writes_values`), or does it hold such a value inline? A class below the top is another object, whose bytes the param's
    /// attributes don't describe (its own class is in the set when such code may write it).
    pub(super) fn code_may_write(&mut self, ty: TyId, depth: u32) -> bool {
        if self.hir.code_written().is_empty() && !self.hir.code_writes_values() {
            return false;
        }
        if depth > 32 {
            return true;
        }
        // An array's header and a tuple's elements, inline in what holds them too (`o.items`).
        if matches!(self.kind(ty), TyKind::Array(_) | TyKind::Tuple(_)) {
            return self.hir.code_writes_values();
        }
        if let TyKind::Adt(d, _) = self.kind(ty) {
            let class = matches!(self.hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Class);
            if class && depth > 0 {
                return false;
            }
            if self.marked(crate::lower::std_defs::not_there::Mark::CodeWritten, d) {
                return true;
            }
        }
        self.part_types(ty)
            .into_iter()
            .any(|p| self.code_may_write(p, depth + 1))
    }

    /// May code of the program not known where it runs replace or drop a function value that a
    /// value of type `ty` leads to: does it write ([`code_may_write`](Self::code_may_write)) an
    /// object on the way there? One found in a function value or an interface value given as it
    /// is, or held in an object of a type not known, counts as replaced: what it captured is not
    /// in its type. A function value held in an object captured no object it is held in, or that
    /// one's class would be counted.
    pub(super) fn fn_replaceable_in(&mut self, ty: TyId) -> bool {
        crate::lower::record::answer("fn_replaceable", ty, |_| self.find_fn_replaceable_in(ty))
    }

    fn find_fn_replaceable_in(&mut self, ty: TyId) -> bool {
        if self.holds_code_inline(ty, 0) {
            return true;
        }
        if self.hir.code_written().is_empty() && !self.hir.code_writes_values() {
            return false;
        }
        if let Some(&r) = self.fn_replaceable_memo.get(&ty) {
            return r;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![ty];
        let mut found = false;
        while let Some(t) = work.pop() {
            if !seen.insert(t) || !self.reaches_fn(t) {
                continue;
            }
            found = matches!(self.kind(t), TyKind::Dyn(..)) || self.code_may_write(t, 0);
            if found {
                break;
            }
            match self.kind(t) {
                TyKind::Array(e) => work.push(e),
                TyKind::Adt(..) if self.is_class(t) => match self.class_family_fields(t) {
                    Some(parts) => work.extend(parts),
                    None => {
                        found = true;
                        break;
                    }
                },
                _ => work.extend(self.part_types(t)),
            }
        }
        self.fn_replaceable_memo.insert(ty, found);
        found
    }

    /// Is a value of type `ty` a function or interface value, or does it hold one inline?
    fn holds_code_inline(&mut self, ty: TyId, depth: u32) -> bool {
        match self.kind(ty) {
            TyKind::Closure(_) | TyKind::FnPtr { .. } | TyKind::Dyn(..) => true,
            TyKind::Array(e) => depth > 32 || self.holds_code_inline(e, depth + 1),
            TyKind::Adt(..) if self.is_class(ty) => false,
            _ => {
                depth > 32
                    || (self.part_types(ty).into_iter())
                        .any(|p| self.holds_code_inline(p, depth + 1))
            }
        }
    }
}
