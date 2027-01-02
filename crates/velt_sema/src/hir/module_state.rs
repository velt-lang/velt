//! Module constants and the module state: the globals of `Program::defs` and the slots that
//! hold module-level `let`s (hir_encodings.md "Module state"). Part of the HIR contract.

use velt_common::Span;

use super::{CTy, Callee, DefId, Expr, ExprKind, TyId};

/// Module-level `let`s: one slot each in a process-wide tuple (hir_encodings.md "Module state").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleState {
    /// The state tuple: element `i` is the type of slot `i`.
    pub ty: TyId,
    /// The global of each slot, in initialization order (Node's module evaluation order), but where
    /// `keys` says another.
    pub slots: Vec<DefId>,
    /// In a version of `velt dev` after the first (`crate::closure_names`), where a slot keeps its place and
    /// a new one comes after the end: the number each is initialized by, lowest first. Empty: in the order of
    /// `slots`. Additive.
    pub keys: Vec<u32>,
    /// The places there, ascending, of slots that are no more: nothing initializes or reads one, and what
    /// `slots` has there is some other's. Additive.
    pub gone: Vec<u32>,
    /// How many slots come before the root file's declarations, which the entry `main` initializes
    /// where they stand among its statements (`Intrinsic::InitSlots`, #1438): all of them when the
    /// state's initializer initializes every slot. Additive.
    pub deferred: u32,
    /// The slots of the modules `package.velt` lists in `workers.process` (#5224), ascending:
    /// one copy for the whole process, which a worker's isolate reaches under the module lock as
    /// `main` does, where it has its own copy of every other slot. Empty in a program without
    /// them. Additive.
    pub process: Vec<u32>,
    /// The declared functions of the app's modules and of the `workers.process` ones, ascending: a
    /// property the program gives one is the program's, not a worker's to change (#5423).
    /// Additive.
    pub fns: Vec<DefId>,
}

impl ModuleState {
    /// So far apart are the keys of a first version's slots: a new one's has room between them.
    pub(crate) const APART: u32 = 1 << 12;

    /// The places of the slots there are, in initialization order.
    pub fn in_order(&self) -> Vec<u32> {
        let mut all: Vec<u32> = (0..self.slots.len() as u32).collect();
        if !self.keys.is_empty() {
            all.retain(|&i| !self.is_gone(i));
            all.sort_by_key(|&i| self.keys[i as usize]);
        }
        all
    }

    /// Is place `i` one of [`Self::gone`]?
    pub fn is_gone(&self, i: u32) -> bool {
        self.gone.binary_search(&i).is_ok()
    }

    /// The number of slot `i` by which the running program knows it, its initializer's too: those of the
    /// slots initialized before it are lower. `dev`: in a program for `velt dev`, whose next versions give
    /// it to the same slot.
    pub fn key(&self, i: u32, dev: bool) -> u32 {
        match self.keys.get(i as usize) {
            Some(&key) if dev => key,
            Some(key) => self
                .keys
                .iter()
                .zip(0..)
                .filter(|&(k, i)| k < key && !self.is_gone(i))
                .count() as u32,
            None if dev && self.slots.len() < (u32::MAX / Self::APART) as usize => {
                (i + 1) * Self::APART
            }
            None => i,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GlobalDef {
    pub name: String,
    pub ty: TyId,
    /// Evaluated at each use (a constant expression, or pure calls and closures, sema
    /// `body::pure_init`), except a table: an array literal that lowering stores once as data,
    /// and a module-level `let` (`slot`), which the module state's initializer evaluates once.
    pub init: Expr,
    pub span: Span,
    /// A module-level `let`: a slot of `Program::module_state` (its index is its position in
    /// `ModuleState::slots`, a fact of the whole program, so a std global is the same definition
    /// in every program, #2943). `Global(d)` is then a place that is read, written and borrowed
    /// like a field.
    pub is_slot: bool,
    /// `declare c const` (docs/internals/design/c-ffi.md): `init` is a placeholder, and lowering
    /// reads the value the C headers gave. Additive.
    pub c_const: Option<CConst>,
    /// `declare c("<library>") let name: T;` (or `const`; docs/internals/design/c-ffi.md "C
    /// variables"): `init` is a placeholder, and lowering reads (and assigns) the C library's
    /// variable in place, through its link symbol. Additive.
    pub c_global: Option<CGlobal>,
    /// A module-level `let` or `var` declared `weak T | null` with `T` a class (#3119,
    /// docs/internals/design/cycles.md "`weak T`"): `ty` is the read type, and the slot holds the
    /// target's slot in the weak core, as a `weak` local does (`LocalDef::weak`). Every read is
    /// `Intrinsic::WeakRead` of the bare `Global(d)`, so a bare one is only that operand, an
    /// `Assign`'s place or the initializer's target. Additive.
    pub weak: bool,
}

impl GlobalDef {
    /// Does the initializer make its value ([`is_made`])?
    pub fn is_made(&self) -> bool {
        is_made(&self.init)
    }
}

/// Does the initializer `e` make an object, or call a function: is it more than a literal, a name or
/// what those compute? In a program for `velt dev` a constant with such a one is a function of its
/// own (velt_vir lower/constant_fn.rs), and no check of other code looks into it.
pub fn is_made(mut e: &Expr) -> bool {
    while let ExprKind::Upcast(x) | ExprKind::WrapSome(x) | ExprKind::Cast(x) = &e.kind {
        e = x;
    }
    match &e.kind {
        ExprKind::AdtLit { .. } | ExprKind::New { .. } | ExprKind::Tuple(_) => true,
        ExprKind::Call { callee, .. } => !matches!(callee, Callee::Intrinsic(_)),
        _ => false,
    }
}

/// A variable of a C library: `Global(d)` reads it from memory at each use, and an assignment
/// writes it there.
#[derive(Clone, Debug, PartialEq)]
pub struct CGlobal {
    /// The logical library name of `declare c("<library>")`; `"c"` is the platform's C library.
    pub library: String,
    /// The link symbol: the declared name.
    pub symbol: String,
    /// What its value crosses as: an integer, `f32`, `f64`, `bool` or a pointer.
    pub ty: CTy,
    /// Declared with `let`: the program may assign it (`const`: only read).
    pub writable: bool,
}

/// A C constant: what it crosses as, and its value on the build's target, which the compiler
/// driver sets after sema from the package's C headers or its record of them. `None`: this
/// target has no C headers (WebAssembly), and reading it is an error once lowering is done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CConst {
    pub ty: CTy,
    pub value: Option<CValue>,
}

/// The value of a C constant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CValue {
    Int(i128),
    /// A `float` is widened.
    Float(f64),
    Bool(bool),
    Address(u64),
}
