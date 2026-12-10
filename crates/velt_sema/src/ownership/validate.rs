//! After ownership inference: every move must come out of something owned. Reports moves out
//! of array elements, class-instance fields, borrowed parameters / `this`, `for...of` elements
//! and captured variables (each with a `.clone()` hint), and functions used as values whose
//! parameters are owned (a function value's ABI borrows).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId, PassMode, UseMode,
};
use crate::visit;

use super::soft;

/// What validating function `d` reads besides the HIR, gathered on the checking thread
/// (computing it fills caches of the `Ctx`).
struct Input {
    d: DefId,
    kinds: Vec<LocalKind>,
    fixed: bool,
    keeps_fn_params: bool,
    soft: FxHashSet<Span>,
    shared: FxHashMap<DefId, Vec<LocalId>>,
    copy: Vec<bool>,
    /// The body, taken out of the definition while it is checked.
    block: std::sync::Mutex<crate::hir::Block>,
}

/// What validating a function gives: its errors, its body (taken out of [`Input::block`]) with
/// the soft moves that would be invalid made shares, and the closures whose shared captures it
/// pins.
struct Output {
    errors: Vec<Diagnostic>,
    block: crate::hir::Block,
    copied_captures: Vec<(DefId, Vec<LocalId>)>,
}

pub(crate) fn validate_moves(cx: &mut Ctx) {
    let fns: Vec<DefId> = cx.unit_fns();
    let t = std::time::Instant::now();
    // The module constants a function's moves keep (`keep_moved_constants`), each with the
    // first function (its index in `fns`) after whose gathering it is kept: a function
    // validated before that one sees it as a constant, as the sequential pass did.
    let mut kept_at: FxHashMap<DefId, usize> = FxHashMap::default();
    let mut inputs = vec![];
    let mut weight = 0;
    for (i, &d) in fns.iter().enumerate() {
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let info = cx.fn_info(d);
        let (kinds, fixed, keeps_fn_params) = (
            info.local_kinds.clone(),
            info.fixed_modes,
            info.keeps_fn_params,
        );
        let soft: FxHashSet<Span> = info.soft_moves.iter().copied().collect();
        let shared = shared_captures_in(cx, &mut f.body.block);
        for g in keep_moved_constants(cx, &mut f.body.block, &soft) {
            kept_at.entry(g).or_insert(i);
        }
        let copy: Vec<bool> = f.body.locals.iter().map(|l| cx.is_copy(l.ty)).collect();
        weight += f.body.locals.len() + f.body.block.stmts.len();
        // The body is checked out of its definition, which keeps what other functions' checks
        // read of it (its parameters, locals and captures).
        let block = std::mem::replace(&mut f.body.block, empty_block());
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        inputs.push((
            i,
            Input {
                d,
                kinds,
                fixed,
                keeps_fn_params,
                soft,
                shared,
                copy,
                block: std::sync::Mutex::new(block),
            },
        ));
    }
    crate::timings::record("  validate_moves: gather", t.elapsed());
    let t = std::time::Instant::now();
    let done = {
        let cx = &*cx;
        let kept_at = &kept_at;
        crate::par::map(&inputs, weight, |(i, input)| {
            validate(cx, *i, kept_at, input)
        })
    };
    crate::timings::record("  validate_moves: map", t.elapsed());
    let t = std::time::Instant::now();
    for ((_, input), out) in inputs.iter().zip(done) {
        let Some(out) = out else {
            // No definition to check (none is taken out between the phases): the body goes back.
            if let Some(Def::Fn(f)) = &mut cx.defs[input.d.0 as usize] {
                f.body.block = std::mem::replace(&mut *lock(&input.block), empty_block());
            }
            continue;
        };
        let d = input.d;
        cx.diags.extend(out.errors);
        if let Some(Def::Fn(f)) = &mut cx.defs[d.0 as usize] {
            f.body.block = out.block;
        }
        for (c, pinned) in out.copied_captures {
            super::shares::share_captures(cx, c, &pinned);
        }
    }
    crate::timings::record("  validate_moves: apply", t.elapsed());
}

/// Validate the moves of `input.d`, the function at index `at` of the pass: only reads the
/// `Ctx`, and of the other functions only their parameters, locals and captures (their bodies
/// are out of their definitions meanwhile, in their own inputs). The closures' captures this
/// pass makes shares are not read here (`Capture::share`).
fn validate(
    cx: &Ctx,
    at: usize,
    kept_at: &FxHashMap<DefId, usize>,
    input: &Input,
) -> Option<Output> {
    let d = input.d;
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    let mut errors = vec![];
    let mut copied_captures = vec![];
    let kinds = &input.kinds;
    let soft = &input.soft;
    let v = Validator {
        cx,
        d,
        f,
        kinds,
        copy: &input.copy,
        fixed: input.fixed,
        keeps_fn_params: input.keeps_fn_params,
        shared: &input.shared,
        stored: &|g| {
            cx.global(g).is_some_and(|x| x.stored) && kept_at.get(&g).is_none_or(|&k| k <= at)
        },
    };
    let mut block = std::mem::replace(&mut *lock(&input.block), empty_block());
    visit::exprs_mut(&mut block, &mut |e: &mut Expr| {
        if soft.contains(&e.span) && soft::is_moved_place(e) {
            // A `using` variable keeps its value until the end of its block (except for its
            // `await using` cleanup call, which carries the declared name's span), also when
            // it is read narrowed or downcast (`if (m) { const { a } = m; return a; }`).
            if let Some(l) = super::shares::whole_local(e) {
                let using = kinds.get(l.0 as usize) == Some(&LocalKind::Using);
                if using && e.span != f.body.locals[l.0 as usize].span {
                    return soft::make_share(e);
                }
            }
            let mut invalid = vec![];
            v.check(e, &mut invalid);
            if !invalid.is_empty() {
                match super::fn_values::borrowed_fn_copy(
                    v.cx,
                    d,
                    v.f,
                    v.kinds,
                    v.keeps_fn_params,
                    e,
                ) {
                    Some(err) => errors.push(err),
                    // Anything else is shared, a capture of an async closure that may
                    // run on another thread too: each call's state owns a copy of what the
                    // closure captured (velt_vir async_fn/ctor.rs), so two reads of a
                    // capture in one call are one object, as in JS (#1504).
                    None => soft::make_share(e),
                }
                return;
            }
        }
        if let (E::Closure(c), true) = (&e.kind, soft.contains(&e.span)) {
            let pinned = v.shared_captures_pinned(*c);
            if !pinned.is_empty() {
                copied_captures.push((*c, pinned));
            }
        }
        v.check(e, &mut errors)
    });
    Some(Output {
        errors,
        block,
        copied_captures,
    })
}

/// A part moved out of a module constant (`return K.inner`, `const a = K.inner`): the constant is
/// the one object the module state keeps (`crate::kept_consts::keep`), and lowering shares the
/// part from it, as Node refers to it. A soft move shares a part of a new evaluation of the
/// constant otherwise, which only shows for a part with identity (an object, an array).
/// Returns the constants it keeps that were not module state before.
fn keep_moved_constants(
    cx: &mut Ctx,
    b: &mut crate::hir::Block,
    soft: &FxHashSet<Span>,
) -> Vec<DefId> {
    let mut roots = vec![];
    visit::exprs_mut(b, &mut |e: &mut Expr| {
        if soft.contains(&e.span) && !crate::body::pure_init::mutable_identity(cx, e.ty) {
            return;
        }
        let (E::Field {
            base,
            mode: UseMode::Move,
            ..
        }
        | E::UnwrapSome(base, UseMode::Move)
        | E::UnwrapVariant {
            expr: base,
            mode: UseMode::Move,
            ..
        }) = &e.kind
        else {
            return;
        };
        let mut cur: &Expr = base;
        loop {
            match &cur.kind {
                E::Field { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base) => cur = base,
                E::Global(d) => return roots.push(*d),
                _ => return,
            }
        }
    });
    let stored = |cx: &Ctx, d: DefId| cx.global(d).is_some_and(|g| g.stored);
    let mut kept = vec![];
    for d in roots {
        let was = stored(cx, d);
        crate::kept_consts::keep(cx, d);
        if !was && stored(cx, d) {
            kept.push(d);
        }
    }
    kept
}

/// The shared captures (`super::shares::shared_captures`) of every closure created in `b`.
fn shared_captures_in(cx: &mut Ctx, b: &mut crate::hir::Block) -> FxHashMap<DefId, Vec<LocalId>> {
    let mut closures = vec![];
    visit::exprs_mut(b, &mut |e: &mut Expr| {
        if let E::Closure(c) = e.kind {
            closures.push(c);
        }
    });
    closures
        .into_iter()
        .map(|c| (c, super::shares::shared_captures(cx, c)))
        .collect()
}

struct Validator<'a, 'c, 'm> {
    cx: &'c Ctx<'m>,
    d: DefId,
    f: &'a FnDef,
    kinds: &'a [LocalKind],
    /// Shared captures per closure created in the body.
    shared: &'a FxHashMap<DefId, Vec<LocalId>>,
    /// Per local: is its type copyable?
    copy: &'a [bool],
    fixed: bool,
    /// See `FnInfo::keeps_fn_params`.
    keeps_fn_params: bool,
    /// Is the module-level item a constant kept as module state when this function is
    /// validated (`crate::kept_consts::keep`)?
    stored: &'a dyn Fn(DefId) -> bool,
}

impl Validator<'_, '_, '_> {
    fn check(&self, e: &Expr, errors: &mut Vec<Diagnostic>) {
        match &e.kind {
            E::Local(l, UseMode::Move) => self.root(*l, None, e.span, errors),
            E::Field {
                base,
                mode: UseMode::Move,
                ..
            }
            | E::UnwrapSome(base, UseMode::Move)
            | E::UnwrapVariant {
                expr: base,
                mode: UseMode::Move,
                ..
            } => self.projection(e, base, errors),
            E::Index {
                mode: UseMode::Move,
                ..
            } => errors.push(array_move(e.span)),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Clone | Intrinsic::Share),
                args,
            } => {
                if let [a] = args.as_slice() {
                    errors.extend(super::fn_values::borrowed_fn_copy(
                        self.cx,
                        self.d,
                        self.f,
                        self.kinds,
                        self.keeps_fn_params,
                        a,
                    ));
                }
            }
            E::Closure(def) => {
                if let Some(Def::Fn(c)) = &self.cx.defs[def.0 as usize] {
                    let shared = self.shared.get(def).cloned().unwrap_or_default();
                    for cap in c.captures.iter().filter(|c| c.mode == PassMode::Owned) {
                        // An escaping closure keeps its by-value captures: a borrowed function
                        // parameter may be a closure living in a caller's frame
                        // (https://veltlang.com/docs/reference/functions/ "Captures"). A local
                        // one ends with the call, like the parameter.
                        let escaping = self.cx.fn_info(*def).escaping;
                        let outer = Expr {
                            kind: E::Local(cap.outer, UseMode::Copy),
                            ty: self.f.body.locals[cap.outer.0 as usize].ty,
                            span: e.span,
                        };
                        let kept = escaping
                            .then(|| {
                                super::fn_values::borrowed_fn_copy(
                                    self.cx,
                                    self.d,
                                    self.f,
                                    self.kinds,
                                    self.keeps_fn_params,
                                    &outer,
                                )
                            })
                            .flatten();
                        // A copyable variable the closure assigns: copied, or shared in a cell
                        // when the assignment must reach it (`crate::moves`, #904).
                        let copied = self.copy[cap.outer.0 as usize];
                        if let Some(err) = kept {
                            errors.push(err);
                        } else if !shared.contains(&cap.outer) && !copied {
                            self.root(cap.outer, None, e.span, errors);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Moving out of `e` = `base.<field>` / payload of `base`: the path must not go through an
    /// array element, a class instance or a constant, and its root must be owned.
    fn projection(&self, e: &Expr, base: &Expr, errors: &mut Vec<Diagnostic>) {
        let mut cur = base;
        loop {
            if self.cx.class_of(cur.ty).is_some() {
                let note = "use `.clone()` to copy the field's value";
                return errors.push(
                    Diagnostic::error("cannot move a field out of a class instance", e.span)
                        .with_note(note),
                );
            }
            match &cur.kind {
                E::Local(l, _) => {
                    let what = place_text(self.cx, &self.f.body.locals, e);
                    return self.root(*l, Some(&what), e.span, errors);
                }
                E::Index { .. } => return errors.push(array_move(e.span)),
                E::Field { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base) => cur = base,
                // A part of a module-level `let`: lowering shares it, as the state keeps it.
                E::Global(d) if (self.stored)(*d) => return,
                E::Global(_) => {
                    return errors.push(
                        Diagnostic::error("cannot move out of a module constant", e.span)
                            .with_note("use `.clone()` for an owned copy"),
                    )
                }
                _ => return,
            }
        }
    }

    /// The shared variables closure `c` captures by value but may not move (those captures
    /// become shares).
    fn shared_captures_pinned(&self, c: DefId) -> Vec<LocalId> {
        let shared = self.shared.get(&c).cloned().unwrap_or_default();
        shared
            .into_iter()
            .filter(|&outer| {
                let mut invalid = vec![];
                self.root(outer, None, Span::default(), &mut invalid);
                !invalid.is_empty()
            })
            .collect()
    }

    fn param_mode(&self, l: LocalId) -> Option<PassMode> {
        self.f.params.iter().find(|p| p.local == l).map(|p| p.mode)
    }

    /// Moving out of local `l` (or out of `what`, a place rooted at it).
    fn root(&self, l: LocalId, what: Option<&str>, span: Span, errors: &mut Vec<Diagnostic>) {
        let name = &self.f.body.locals[l.0 as usize].name;
        let (msg, note) = match self.kinds.get(l.0 as usize) {
            Some(LocalKind::Param | LocalKind::This) => {
                if matches!(self.param_mode(l), Some(PassMode::Owned | PassMode::Copy)) {
                    return;
                }
                let why = if self.fixed {
                    "parameters of closures and of overridden or interface methods are always borrowed"
                } else {
                    "it is borrowed from the caller"
                };
                let w = what.unwrap_or(name);
                let msg = match what {
                    Some(w) => format!("cannot move `{w}` out of `{name}`, which is borrowed"),
                    None => format!("cannot move out of `{name}`, which is borrowed"),
                };
                (msg, format!("{why}; use `{w}.clone()` for an owned copy"))
            }
            // A mutable element binding is a copy of a copyable element (`for (let x of [1, 2])`,
            // `body/pattern.rs`), not a borrow of it: a closure capturing it by value (one
            // assigning it) takes a copy.
            Some(LocalKind::Elem) if self.f.body.locals[l.0 as usize].mutable => return,
            Some(LocalKind::Elem) => (
                format!(
                    "cannot move out of `{}`, which borrows an array element",
                    what.unwrap_or(name)
                ),
                format!(
                    "use `{}.clone()`, or index the array and `pop()`/swap the element out",
                    what.unwrap_or(name)
                ),
            ),
            Some(LocalKind::Capture) => (
                format!("cannot move captured variable `{name}` out of the closure"),
                format!(
                    "the closure may run more than once; use `{}.clone()`",
                    what.unwrap_or(name)
                ),
            ),
            _ => return,
        };
        errors.push(Diagnostic::error(msg, span).with_note(note));
    }
}

/// Source-like text of a place (`t.name`, `p.pair.0`, `xs[..]`).
pub(super) fn place_text(cx: &Ctx, locals: &[LocalDef], e: &Expr) -> String {
    match &e.kind {
        E::Local(l, _) => locals[l.0 as usize].name.clone(),
        E::UnwrapSome(base, _) | E::UnwrapVariant { expr: base, .. } | E::Downcast(base) => {
            place_text(cx, locals, base)
        }
        E::Index { base, .. } => format!("{}[..]", place_text(cx, locals, base)),
        E::Field { base, index, .. } => {
            let field = match cx.ty.kind(base.ty) {
                crate::hir::TyKind::Adt(d, _) => cx
                    .adt(*d)
                    .and_then(|a| a.fields.get(*index as usize))
                    .map(|f| f.name.clone()),
                _ => None,
            };
            let field = field.unwrap_or_else(|| index.to_string());
            format!("{}.{field}", place_text(cx, locals, base))
        }
        // A `shared<T>` read in place: named by its handle.
        E::Call {
            callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::SharedRead),
            args,
        } if !args.is_empty() => place_text(cx, locals, &args[0]),
        _ => "the value".into(),
    }
}

fn array_move(span: Span) -> Diagnostic {
    Diagnostic::error(
        "cannot move out of an array element; use .clone() or pop()",
        span,
    )
    .with_note("elements stay owned by the array; `xs[i].clone()` makes an owned copy")
}

/// A body with nothing in it, left in a definition while its body is checked apart.
fn empty_block() -> crate::hir::Block {
    crate::hir::Block {
        stmts: vec![],
        value: None,
        span: Span::default(),
    }
}

/// The body of an [`Input`]: only its own function's check takes it.
fn lock(m: &std::sync::Mutex<crate::hir::Block>) -> std::sync::MutexGuard<'_, crate::hir::Block> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
