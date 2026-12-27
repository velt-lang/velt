//! The walk of one live definition's checked code ([`super`]): the definitions it names, the
//! types it has values of, and the constructs in it.

use velt_common::std_hooks::Construct;

use super::{add_walk, constructs, evaluate, kept, kind_bit, sets, Walk};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{self, Callee, DefId, ExprKind as E, Intrinsic as I, TyId, TyKind};
/// Walk the checked code of live definition `d` into `w`; false if it is not checked yet.
pub(super) fn walk_def(cx: &mut Ctx, d: DefId, w: &mut Walk) -> bool {
    // Only a check that made stubs changes the code it walks ([`rebind_stubs`]); otherwise the
    // walk reads it, and a frozen unit's definitions are never written.
    if cx.lazy.stubs.any() && !rebind_stubs(cx, d, w) {
        return false;
    }
    let cx = &*cx;
    let leaves = Leaves {
        sets: super::sets::left_out(cx).then_some(cx),
        noted: &cx.lazy.live.std_noted,
        every: cx.lazy.jit,
    };
    // A check that made stubs has none of std's unit.
    if let Some(one) = kept::kept(cx, d).filter(|_| !cx.lazy.stubs.any()) {
        w.add(one);
        kept::compare(cx, d, leaves, one);
        return true;
    }
    walk_code(cx, d, leaves, w)
}

/// What a walk leaves out of the code it walks ([`Guarded`]).
#[derive(Clone, Copy)]
pub(super) struct Leaves<'a> {
    /// The function an overload set's literal keeps is left out ([`super::sets`]).
    pub(super) sets: Option<&'a Ctx<'a>>,
    /// The names live code noted: the `stdUsed(name)` blocks of the others are left out.
    pub(super) noted: &'a rustc_hash::FxHashSet<String>,
    /// No block is.
    pub(super) every: bool,
}

/// [`walk_def`] of the code as it is.
pub(super) fn walk_code(cx: &Ctx, d: DefId, leaves: Leaves, w: &mut Walk) -> bool {
    let i = d.0 as usize;
    let ty = &cx.ty;
    let any = cx
        .any
        .and_then(|a| ty.table.get(&TyKind::Dyn(a.any, vec![])));
    w.program = super::program_code(cx, d);
    if let DefInfo::Fn(f) = &cx.info[i] {
        w.async_host |= f.host.is_some() && f.is_async;
        w.host_text |= f.host.as_ref().is_some_and(|h| {
            let text = |t: &hir::HostTy| matches!(t, hir::HostTy::Str | hir::HostTy::Bytes { .. });
            h.params.iter().any(text) || text(&h.ret)
        });
        // The runtime's declaration, not the executor's own `declare c` of the symbol. Read from
        // the record: `finalize` makes a declared function's definition only after this walk.
        w.tasks |= f.kind == FnKind::Extern
            && f.c.is_none()
            && velt_common::std_hooks::SCHED_EXTERNS.contains(&f.name.as_str());
    }
    let visit = |e: &hir::Expr, w: &mut Walk| walk_one(cx, e, w);
    let Leaves { sets, noted, every } = leaves;
    match (&cx.defs[i], &cx.info[i]) {
        (Some(hir::Def::Fn(f)), info) => {
            if let DefInfo::Fn(fi) = info {
                for e in fi.params.iter().filter_map(|p| p.default.as_ref()) {
                    crate::visit_ref::exprs_in(e, &mut |e| visit(e, w));
                }
                // Thrown and not caught, it is reported as `console.log` prints it: lowering
                // builds that from the signature, whatever the body throws. (`hir::FnDef::throws`
                // is filled in later, by `finalize::build_defs`.)
                let thrown = fi.declared_throws.as_ref().and_then(|d| d.ty);
                w.thrown.extend(thrown);
                w.formats.extend(thrown);
            }
            w.refs.extend(super::roots::rest_entry(cx, d));
            if f.name == crate::KEPT_LIST && crate::lists_kept(f) {
                // A pair of its list shows what it was made from (velt_vir lower/lazy_parts.rs).
                w.formats.extend(any);
            }
            for t in f.body.locals.iter().map(|l| l.ty).chain([f.ret]) {
                note_ty(ty, t, w);
            }
            // A `weak` local's `let`, reads and drop call the weak core's slot hooks (velt_vir
            // `weak_fields`).
            if f.body.locals.iter().any(|l| l.weak) {
                w.constructs |= Construct::Weak.bit();
            }
            if f.is_generator {
                w.generators[f.is_async as usize] = true;
            }
            // An async closure that copies its captures for each call, as for a call on another
            // thread (`crate::transfer_starts`).
            if crate::transfer_starts::copies_captures(f) {
                w.constructs |= Construct::Transfer.bit();
            }
            w.tasks |= f.is_async;
            let mut v = Guarded {
                cx,
                sets,
                w,
                d,
                noted,
                every,
                skip: Default::default(),
            };
            crate::visit_ref::block(&f.body.block, &mut v);
            true
        }
        (None, DefInfo::Fn(_)) => false,
        (_, DefInfo::Global(g)) => {
            if g.state != crate::defs::BodyState::Done {
                return false;
            }
            note_ty(ty, g.ty, w);
            // A `weak` module `let`'s initializer, reads and drop call the slot hooks.
            if g.weak {
                w.constructs |= Construct::Weak.bit();
            }
            // A stored global, or a constant of the program's, kept later (kept_consts.rs).
            w.module_state |= g.stored || !cx.modules[g.module].is_std;
            if let Some(e) = &g.init {
                let mut v = Guarded {
                    cx,
                    sets,
                    w,
                    d,
                    noted,
                    every: true,
                    skip: Default::default(),
                };
                crate::visit_ref::expr(e, &mut v);
            }
            true
        }
        _ => true,
    }
}

/// The walk of a function's body: every expression, but the `then` block of an
/// `if (stdUsed(name) …)` whose name live code hasn't noted yet ([`std_guard`]), which lowering
/// leaves out too. Only the block's expressions are left out: the function's locals count, so
/// std declares none in such a block.
struct Guarded<'a> {
    cx: &'a Ctx<'a>,
    /// The function an overload set's literal keeps is left out ([`super::sets`]).
    sets: Option<&'a Ctx<'a>>,
    w: &'a mut Walk,
    d: DefId,
    noted: &'a rustc_hash::FxHashSet<String>,
    /// A `velt dev` build (`CheckOptions::jit`) walks every such block. Its lowering is seeded
    /// with the running version's notes (velt_vir `lower/boxing/seed.rs`), so it compiles the
    /// blocks of names this version no longer notes, and it must: the running version's values
    /// are kept over a swap, and a `Date` held in module state still reaches `anyPrimitive`'s
    /// test for one after the edit removed the last `new Date`.
    every: bool,
    skip: rustc_hash::FxHashSet<*const hir::Expr>,
}

impl crate::visit_ref::Visit for Guarded<'_> {
    fn stmt(&mut self, s: &hir::Stmt) {
        let hir::StmtKind::If { cond, then, .. } = &s.kind else {
            return;
        };
        let Some(name) = std_guard(cond).filter(|n| !self.every && !self.noted.contains(*n)) else {
            return;
        };
        self.w.std_guarded.push((name.to_string(), self.d));
        let skip = &mut self.skip;
        crate::visit_ref::exprs(then, &mut |e| _ = skip.insert(e as *const hir::Expr));
    }

    fn expr(&mut self, e: &hir::Expr) {
        if !self.skip.is_empty() && self.skip.contains(&(e as *const hir::Expr)) {
            return;
        }
        if let Some(cx) = self.sets {
            self.w.set_read |= super::sets::reads_fn(cx, e);
            if let Some(f) = super::sets::set_fn(cx, e) {
                self.w.sets_left.push(self.d);
                let skip = &mut self.skip;
                crate::visit_ref::exprs_in(f, &mut |e| _ = skip.insert(e as *const hir::Expr));
            }
        }
        let props = self.w.constructs & Construct::FnProps.bit();
        walk_one(self.cx, e, self.w);
        if crate::transfer_starts::by_value(self.cx, e) == Some(false) {
            // Not so once a class that extends the value's is there, the program's or one of a
            // std module loaded later: the definition is walked again then, and what is kept of
            // std's unit has no walk of it.
            let class = crate::transfer_starts::class_of_value(self.cx, e);
            let waits = (class.map_or_else(String::new, extended), self.d);
            if self.w.std_guarded.last() != Some(&waits) {
                self.w.std_guarded.push(waits);
            }
        }
        // Without a view a record's code for one gives no function a property. The definition is
        // walked again once there can be one.
        if on_view(e) && !self.every && !self.noted.contains(super::guards::RECORD_VIEWS) {
            self.w.constructs = self.w.constructs & !Construct::FnProps.bit() | props;
            let waits = (super::guards::RECORD_VIEWS.to_string(), self.d);
            if self.w.std_guarded.last() != Some(&waits) {
                self.w.std_guarded.push(waits);
            }
        }
    }
}

/// What is noted (`Live::std_noted`) once class `d` has a subclass ([`note_extended`]), for the
/// definitions that take a value of it for flat (`transfer_starts::by_value`).
fn extended(d: DefId) -> String {
    format!("extended {}", d.0)
}

/// Classes `bases` have a subclass from now on: a program's own are known before the first walk, but
/// by the unit those of a std module it loads later aren't (`PerformanceMark`, of a
/// `PerformanceEntry` a function was walked with).
pub(in crate::body::lazy_std) fn note_extended(cx: &mut Ctx, bases: &[DefId]) {
    let waiting = &cx.lazy.live.std_guarded;
    let noted: Vec<String> = (bases.iter().map(|&d| extended(d)))
        .filter(|n| waiting.iter().any(|(w, _)| w == n))
        .collect();
    if !noted.is_empty() {
        super::std_uses::note_std_uses(cx, noted, vec![]);
    }
}

/// In a debug compiler, once the walk is over: no definition may still take a value for flat whose
/// class has a subclass ([`note_extended`] has them walked again). A program that misses the
/// transfer map for it alone would be compiled without; most have it for something else too.
pub(super) fn check_flat(cx: &Ctx) {
    if cfg!(debug_assertions) {
        for (waits, of) in &cx.lazy.live.std_guarded {
            let class = waits.strip_prefix("extended ").and_then(|d| d.parse().ok());
            if class.is_some_and(|d| cx.lazy.extended(DefId(d))) {
                panic!("ICE: {of:?} takes a class for flat that has a subclass ({waits})");
            }
        }
    }
}

/// [`walk_expr`], and whether a value that says it alone starts a transfer.
pub(super) fn walk_one(cx: &Ctx, e: &hir::Expr, w: &mut Walk) {
    walk_expr(&cx.ty, e, w);
    if crate::transfer_starts::by_value(cx, e) == Some(true) {
        w.constructs |= Construct::Transfer.bit();
    }
}

/// Is `e` a call of an intrinsic of a record that is a view (velt_vir `record_view.rs`)?
fn on_view(e: &hir::Expr) -> bool {
    matches!(
        &e.kind,
        E::Call {
            callee: Callee::Intrinsic(
                I::RecordViewSync
                    | I::RecordViewIs
                    | I::RecordViewGet
                    | I::RecordViewHas
                    | I::RecordViewIn
                    | I::RecordViewSet
                    | I::RecordViewDelete
                    | I::RecordViewKeys
                    | I::RecordViewProxy
            ),
            ..
        }
    )
}

/// The name of condition `cond` when it is `stdUsed(name)` or starts with `stdUsed(name) && …`:
/// false, and its block left out by lowering, until a `noteStdUse(name)` is compiled. So are
/// `recordViewIs(r)` in a program that makes no view ([`super::guards::RECORD_VIEWS`]) and
/// `!isExactClass(x)` in one that extends no class of std's ([`super::guards::EXTENDED`]).
pub(super) fn std_guard(cond: &hir::Expr) -> Option<&str> {
    match &cond.kind {
        E::Call {
            callee: Callee::Intrinsic(I::RecordViewIs),
            ..
        } => Some(super::guards::RECORD_VIEWS),
        E::Unary {
            op: hir::UnOp::Not,
            expr,
        } if matches!(
            &expr.kind,
            E::Call {
                callee: Callee::Intrinsic(I::IsExactClass),
                ..
            }
        ) =>
        {
            Some(super::guards::EXTENDED)
        }
        E::Call {
            callee: Callee::Intrinsic(I::StdUsed),
            args,
        } => match args.first().map(|a| &a.kind) {
            Some(E::Lit(hir::Lit::Str(n))) => Some(n),
            _ => None,
        },
        E::Logical {
            op: hir::LogicOp::And,
            lhs,
            ..
        } => std_guard(lhs),
        _ => None,
    }
}

/// In a check that made stubs, the calls of bound stubs in live definition `d`'s code (its
/// parameters' defaults, body, initializer) and its throw sources name the hooks' definitions;
/// a call of an unbound one is noted in `w.stub_calls`. False, as [`walk_def`] answers, for a
/// global not yet checked, whose walk drops what the batch noted so far, as it always has.
fn rebind_stubs(cx: &mut Ctx, d: DefId, w: &mut Walk) -> bool {
    let i = d.0 as usize;
    let stubs = &cx.lazy.stubs;
    if let DefInfo::Fn(f) = &mut cx.info[i] {
        stubs.rebind_throws(&mut f.throw_srcs);
    }
    let mut stub_calls = std::mem::take(&mut w.stub_calls);
    let mut note = |e: &mut hir::Expr| stubs.note(d, e, &mut stub_calls);
    match (&mut cx.defs[i], &mut cx.info[i]) {
        (Some(hir::Def::Fn(f)), info) => {
            if let DefInfo::Fn(fi) = info {
                for e in fi.params.iter_mut().filter_map(|p| p.default.as_mut()) {
                    crate::visit::exprs_in(e, &mut note);
                }
            }
            crate::visit::exprs_mut(&mut f.body.block, &mut note);
        }
        (_, DefInfo::Global(g)) => {
            if g.state != crate::defs::BodyState::Done {
                return false;
            }
            if let Some(e) = &mut g.init {
                crate::visit::exprs_in(e, &mut note);
            }
        }
        _ => {}
    }
    w.stub_calls = stub_calls;
    true
}

/// Record type `t` of live code: a scalar by its kind only (it opens implementations and has
/// no parts), anything else to [`super::live_types`].
#[inline]
fn note_ty(ty: &crate::types::Types, t: TyId, w: &mut Walk) {
    match ty.kind(t) {
        k @ (TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Symbol
        | TyKind::Simd(_)
        | TyKind::Literal(_)) => w.kinds |= kind_bit(k),
        TyKind::Unit | TyKind::Never | TyKind::Error => {}
        _ => {
            if w.last_type != Some(t) {
                w.last_type = Some(t);
                w.types.push(t);
            }
        }
    }
}

/// The program's code gives `to` (`Walk::given`) the type arguments `targs`.
fn note_given(w: &mut Walk, to: Option<DefId>, targs: &[TyId]) {
    if w.program {
        w.given.extend(targs.iter().map(|&t| (to, t)));
    }
}

pub(super) fn walk_expr(ty: &crate::types::Types, e: &hir::Expr, w: &mut Walk) {
    // The function named in `fnAddress(f)` (the call's first argument, visited right after it) is
    // live, but no function value is made: its type would make std's `Function` methods live,
    // and with them arrays.
    let address = std::mem::take(&mut w.fn_address);
    if !(address && matches!(e.kind, E::FnRef(..))) {
        note_ty(ty, e.ty, w);
    }
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(I::FnAddress),
            ..
        } => w.fn_address = true,
        // `exportedAddress`: the index of the C function in `Ctx::c_exports`.
        E::Call {
            callee: Callee::Intrinsic(I::ExportedAddress),
            args,
        } => {
            if let Some(E::Lit(hir::Lit::Int(index))) = args.first().map(|a| &a.kind) {
                w.exports.push(*index as usize);
            }
        }
        E::Call {
            callee: Callee::Def(d, targs),
            ..
        }
        | E::FnRef(d, targs) => {
            w.refs.push(*d);
            w.types.extend(targs);
            w.targs.extend(targs);
            note_given(w, Some(*d), targs);
        }
        E::Global(d) | E::Closure(d) => w.refs.push(*d),
        E::Call {
            callee: Callee::Intrinsic(I::AnyCall),
            args,
        } if w.program && super::own_json::calls_fn_method(args) => {
            w.std_noted.push(super::own_json::FN_METHODS.to_string());
        }
        // It may be a key an object is given ([`super::own_json`]).
        E::Lit(hir::Lit::Str(s)) if w.program && s == crate::hooks::TO_JSON => {
            w.std_noted.push(super::OWN_TO_JSON.to_string());
        }
        E::AdtLit { type_args, .. } | E::Variant { type_args, .. } | E::New { type_args, .. } => {
            w.types.extend(type_args);
            w.targs.extend(type_args);
            let of = match ty.kind(e.ty) {
                TyKind::Adt(d, _) => Some(*d),
                _ => None,
            };
            note_given(w, of, type_args);
        }
        E::ToDyn { expr, .. } => {
            w.formats.push(expr.ty);
            w.into_any.push((expr.ty, e.ty));
        }
        E::Throw(v) => {
            w.formats.push(v.ty);
            w.thrown.push(v.ty);
        }
        E::Call {
            callee: Callee::Intrinsic(I::ToString | I::TemplateToString),
            args,
        } => {
            w.texts.extend(args.iter().map(|a| a.ty));
            w.prints.extend(args.iter().map(|a| (a.ty, true)));
        }
        // As `ToString`, and the object's `valueOf()` may give a number of any kind.
        E::Call {
            callee: Callee::Intrinsic(I::ConcatToString),
            args,
        } => {
            w.texts.extend(args.iter().map(|a| a.ty));
            w.prints.extend(args.iter().map(|a| (a.ty, true)));
            w.texts.extend([ty.f64, ty.i64, ty.u64]);
        }
        E::Call {
            callee: Callee::Intrinsic(I::Print | I::PrintErr),
            args,
        } => {
            let (float, glued) = super::super::number_text::printed(ty, args);
            w.prints_float |= float;
            w.hidden |= literal_has_o(args);
            w.prints.extend(glued.iter().map(|&t| (t, false)));
            w.formats.extend(glued);
        }
        E::Call {
            callee:
                Callee::Intrinsic(i @ (I::Inspect | I::InspectNested | I::ErrorText | I::Uncaught)),
            args,
        } => {
            w.formats.extend(args.iter().map(|a| a.ty));
            // `inspectNested` writes a value inside another, which the outer value's layout breaks.
            if !matches!(i, I::InspectNested) {
                w.prints.extend(args.iter().map(|a| (a.ty, false)));
            }
        }
        E::Call {
            callee: Callee::Intrinsic(I::AnyTo | I::AnyToExact),
            ..
        } => w.conversions.push(e.ty),
        E::Call {
            callee: Callee::Intrinsic(I::NoteStdUse),
            args,
        } => {
            if let Some(E::Lit(hir::Lit::Str(n))) = args.first().map(|a| &a.kind) {
                w.std_noted.push(n.clone());
            }
        }
        E::Call {
            callee:
                Callee::Intrinsic(i @ (I::CatchUnwind | I::CatchUnwindAt | I::PerfNow | I::DateNow)),
            ..
        } => {
            let clock = matches!(i, I::PerfNow | I::DateNow);
            w.constructs |= [Construct::CatchUnwind, Construct::Clock][usize::from(clock)].bit();
        }
        E::Call {
            callee: Callee::Intrinsic(I::NativeCallbackTrampoline | I::NativeCallbackDrain),
            ..
        } => w.constructs |= Construct::NativeCallback.bit(),
        E::Call {
            callee: Callee::Intrinsic(I::CFunctionOf),
            ..
        } => w.constructs |= Construct::CFunction.bit(),
        E::Call {
            callee:
                Callee::Intrinsic(
                    I::WeakMapSet
                    | I::WeakMapGet
                    | I::WeakMapHas
                    | I::WeakMapDelete
                    | I::WeakMapValue
                    | I::WeakRefNew
                    | I::WeakRefDeref
                    | I::WeakMapDrop
                    | I::WeakRefDrop,
                ),
            ..
        } => w.constructs |= Construct::Weak.bit(),
        // A code unit of a string: past the inline read of an ASCII one, lowering calls std's
        // translation (velt_vir `lower/strings.rs` `str_char_code_at`).
        E::Call {
            callee: Callee::Intrinsic(I::StrCharCodeAt),
            ..
        } => w.constructs |= Construct::CharCode.bit(),
        // An object spread into JSX props held as a record (velt_vir `extra_spread.rs`).
        E::Call {
            callee: Callee::Intrinsic(I::SpreadExtra),
            ..
        } => w.constructs |= Construct::SpreadRecord.bit(),
        // A `Mutex`'s `with`: std's inline lock (velt_vir `async_fn/sync.rs`). An `RwLock`'s
        // `write` lowers through the same intrinsic and marks it too, unused. Its callback's
        // result leaves the lock transferred (`leave_lock`).
        E::Call {
            callee: Callee::Intrinsic(i @ I::MutexWith),
            ..
        } => w.constructs |= Construct::Mutex.bit() | transfer_bit(*i),
        // An `RwLock` made, or read: std's reads, writes and read mode (velt_vir
        // `async_fn/sync.rs`, `rc.rs`). An `RwLock` written that live code never made (a field
        // that stays null) is marked by its type (live.rs `live_types_of`).
        E::Call {
            callee: Callee::Intrinsic(I::RwLockNew),
            ..
        } => w.constructs |= Construct::RwLock.bit(),
        E::Call {
            callee: Callee::Intrinsic(i @ I::LockRead),
            ..
        } => w.constructs |= Construct::RwLock.bit() | transfer_bit(*i),
        // What can start a transfer of a value to another thread: std's transfer map
        // (`crate::transfer_starts`; velt_vir's `transfer_sites` test lists where lowering starts
        // one, with the intrinsic that covers it).
        E::Call {
            callee: Callee::Intrinsic(i),
            ..
        } if crate::transfer_starts::intrinsic(*i) => {
            // The others are told by their value ([`walk_one`]).
            if !crate::transfer_starts::told_by_value(*i) {
                w.constructs |= transfer_bit(*i);
            }
        }
        // A yield or a sleep is a leaf of the executor (velt_vir `sched_job`: `schedYieldFut`,
        // `schedSleep`), even kept as a promise in code that is not async.
        E::Call {
            callee: Callee::Intrinsic(I::YieldNow | I::Sleep),
            ..
        } => w.tasks = true,
        E::Call {
            callee: Callee::Dyn {
                method_type_args, ..
            },
            ..
        } => {
            w.types.extend(method_type_args);
            w.targs.extend(method_type_args);
            note_given(w, None, method_type_args);
        }
        E::Call {
            callee:
                Callee::ParamMethod {
                    iface,
                    method_type_args,
                    iface_args,
                    ..
                },
            ..
        } => {
            w.ifaces.push(*iface);
            w.types.extend(method_type_args.iter().chain(iface_args));
            w.targs.extend(method_type_args);
            note_given(w, None, method_type_args);
        }
        // A write through `any` (also `o[k] = v` where `o` may be one once instantiated) and a
        // record view: function values may get properties there (velt_vir `any_fn_props.rs`,
        // `record_view.rs`).
        E::Call {
            callee: Callee::Intrinsic(I::AnySet | I::AnySetIndex),
            ..
        } => {
            crate::any_iface_sites::KeySources::note_write(&mut w.any_written, e);
            w.constructs |= Construct::FnProps.bit()
        }
        _ if on_view(e) => {
            crate::any_iface_sites::KeySources::note_write(&mut w.any_written, e);
            w.constructs |= Construct::FnProps.bit()
        }
        // A generic body's `o[k]`: of a record, a number key is its text (velt_vir
        // `spread_object.rs` `key_as`).
        E::Call {
            callee: Callee::Intrinsic(i @ (I::KeyRead | I::KeyWrite)),
            args,
        } => {
            w.texts.extend([ty.f64, ty.i64, ty.u64]);
            let open = args
                .first()
                .is_some_and(|o| matches!(ty.kind(o.ty), TyKind::Dyn(..) | TyKind::Param(_)));
            if open && *i == I::KeyWrite {
                w.constructs |= Construct::FnProps.bit()
            }
        }
        kind => {
            w.constructs |= constructs::pow_bit(ty, kind)
                | constructs::eq_bit(ty, kind)
                | constructs::order_bit(ty, kind)
        }
    }
}

/// `Construct::Transfer` for a call of intrinsic `i` that starts a transfer
/// (`crate::transfer_starts::intrinsic`), else nothing.
fn transfer_bit(i: I) -> velt_common::std_hooks::ConstructSet {
    match crate::transfer_starts::intrinsic(i) {
        true => Construct::Transfer.bit(),
        false => 0,
    }
}

/// Has a print's first argument, a string literal, a `%o` that formats an argument (velt_vir
/// `console_format.rs` formats such a line)?
fn literal_has_o(args: &[hir::Expr]) -> bool {
    let Some(E::Lit(hir::Lit::Str(fmt))) = args.first().map(|a| &a.kind) else {
        return false;
    };
    let split = crate::console_format::split(fmt, args.len().saturating_sub(1));
    split.is_some_and(|s| {
        (s.pieces.iter()).any(|p| matches!(p, crate::console_format::Piece::Arg(b'o', _)))
    })
}

/// The field defaults and redefined initializers of live class or struct `d` (its constructor
/// runs them). Whether std's or the program's, their text conversions count for the float hooks.
pub(super) fn defaults(cx: &mut Ctx, d: DefId) {
    let mut w = Walk::default();
    let ty = &cx.ty;
    if let DefInfo::Adt(a) = &cx.info[d.0 as usize] {
        for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
            crate::visit_ref::exprs_in(e, &mut |e| walk_expr(ty, e, &mut w));
        }
        for e in a.redefined.iter().filter_map(|r| r.init.as_ref()) {
            crate::visit_ref::exprs_in(e, &mut |e| walk_expr(ty, e, &mut w));
        }
    }
    crate::body::recheck::once_done::no_orphans(cx, d, &w.refs);
    cx.lazy.live.texts.extend(&w.texts);
    let boxed = sets::boxed(cx, &w, (0, 0));
    sets::note_held(cx, (&w.formats, &boxed), &w.targs, true);
    evaluate(cx, &w);
    add_walk(cx, w);
}
