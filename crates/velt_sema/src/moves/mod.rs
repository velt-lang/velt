//! Flow-sensitive ownership check over a function's HIR: use after move and use before init.
//!
//! State per program point: see [`state`]. Branches join with OR, so a value moved in one
//! branch is an error to use after the branch. Loops iterate to a fixpoint silently, then run
//! one reporting pass ([`loops`]), so a move inside a loop body is reported at its
//! second-iteration use. A use blames every move that reaches it (a soft move in a loop body
//! and one before the loop, one per branch). Assignment re-initializes. Moves are tracked per
//! place path (`p.first` and `p.second` can be moved separately; [`expr`]); any use of a place
//! overlapping a moved path is an error. Escaping closures move the variables they capture by
//! value. A `using` local is never moved: it is disposed at the end of its block.

mod elements;
mod expr;
mod keeps;
mod kept;
mod loops;
mod per_fn;
mod state;
mod tries;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Capture, Def, DefId, LocalDef, LocalId, Pat, PatKind, Stmt, StmtKind, TyId, TyKind,
    UseMode,
};
use loops::LoopFlow;
use per_fn::{check_fn, FnInput, Tables};
use state::{join, Flow, MoveKind, State};

struct Moves<'a> {
    locals: &'a [LocalDef],
    /// Per local: declared with `using` / `await using`.
    using: Vec<bool>,
    captures: &'a FxHashMap<DefId, Vec<Capture>>,
    /// Closures that are stored or returned (they capture by value).
    escaping: &'a FxHashSet<DefId>,
    /// Non-escaping closures held in a local, by local (`crate::ownership::held_closures`):
    /// each call through the local uses what the closure borrows.
    held: FxHashMap<LocalId, DefId>,
    /// The local a `let` being checked binds (the holder of a closure literal initializer).
    holder: Option<LocalId>,
    /// The `let` locals of each block being checked (innermost last).
    open: Vec<Vec<usize>>,
    /// Inside a `for` loop's step (`i++`): each iteration has its own binding of a variable the
    /// loop's head declares (`per_iteration`) in JS, so a closure's copy of one is what JS sees
    /// too.
    in_step: bool,
    /// Per local: declared by the head of a `for (let …)` loop ([`Outcome::per_iteration`]).
    per_iteration: Vec<bool>,
    never: TyId,
    /// Per local of the function: is its value shared (`Ctx::is_shared_value`) rather than
    /// moved when an escaping closure captures it and it is used again?
    shared: Vec<bool>,
    /// Per local of the function: does it hold a promise (one consumer: a note on its moves)?
    promise: Vec<bool>,
    report: bool,
    errors: Vec<Diagnostic>,
    loops: Vec<LoopFlow>,
    /// Soft moves of this function (`FnInfo::soft_moves`) and those whose place is used again
    /// (with the local used again: a closure's soft move is one per captured variable).
    soft: FxHashSet<Span>,
    reused: FxHashSet<(Span, LocalId)>,
    /// Per escaping closure: the enclosing variables it captures by value and assigns.
    writers: &'a FxHashMap<DefId, FxHashSet<LocalId>>,
    /// Per closure that doesn't escape: the enclosing variables a closure created in it keeps by
    /// value (`kept_captures`).
    kept: &'a FxHashMap<DefId, FxHashSet<LocalId>>,
    /// Closures each call of which has a state of its own that shares the captured variables:
    /// generator closures (`function*` expressions) and local async closures
    /// (`FnDef::shares_captures`); true for generators.
    generators: &'a FxHashMap<DefId, bool>,
    /// Per local: may it live in a shared cell (not a promise, no async closure captures it)?
    boxable: Vec<bool>,
    /// Per local: an async closure that may run on another thread captures it.
    threaded: Vec<bool>,
    /// The variables reported as assigned by a closure created in this one, with where
    /// ([`Moves::nested_writes`]).
    nested: Vec<(String, Span)>,
    /// Locals that need a shared cell (`LocalDef::boxed`, see `crate::ownership::cells`).
    boxed: FxHashSet<LocalId>,
    /// The capture locals of this function (when it is a closure that shares them with its
    /// creator: not an async closure that may run on another thread, which copies them).
    own_captures: FxHashSet<LocalId>,
    /// The open `try` bodies and handlers (innermost last), see [`tries`].
    tries: Vec<tries::TryFrame>,
    /// Per local: a `const` that closures in its initializer capture before it is assigned
    /// (`body::late_consts`; they check that it is assigned when they read it).
    late: Vec<bool>,
    /// The use being checked is a closure's capture.
    capturing: bool,
    /// Late `const`s reported as not shareable.
    late_reported: FxHashSet<LocalId>,
}

/// Variables of the program.
type Vars = FxHashSet<(DefId, LocalId)>;

/// What the move dataflow found besides errors.
#[derive(Default)]
pub(crate) struct Outcome {
    /// Per function: the soft moves whose place is used again, with the local used again (they
    /// become shares, `crate::ownership::soft`; for a closure, only the captures of that local).
    pub reused: FxHashMap<DefId, FxHashSet<(Span, LocalId)>>,
    /// Per function: the variables that need a shared cell (`crate::ownership::cells`).
    pub boxed: FxHashMap<DefId, FxHashSet<LocalId>>,
    /// The `for (let …)` variables the loop's update assigns: JS gives each iteration its own,
    /// which the update copies into the next one, so none of them may be one cell for all
    /// iterations (`crate::ownership::cells`).
    pub per_iteration: FxHashSet<(DefId, LocalId)>,
}

/// Check every function body.
pub(crate) fn check_all(cx: &mut Ctx) -> Outcome {
    // The unit's functions (`crate::units`): the closures a function makes are of its unit, so
    // the tables below need nothing of a finished unit.
    let unit = cx.unit_defs();
    let mut captures = FxHashMap::default();
    let mut escaping = FxHashSet::default();
    for &i in &unit {
        if let Some(Def::Fn(f)) = &cx.defs[i] {
            let def = DefId(i as u32);
            captures.insert(def, f.captures.clone());
            if cx.try_fn(def).is_some_and(|info| info.escaping) {
                escaping.insert(def);
            }
        }
    }
    let never = cx.ty.never;
    // A finished unit's are not read (reading one of its definitions decodes it).
    let local_tys: Vec<Vec<TyId>> = (0..cx.defs.len())
        .map(|i| match cx.of_unit(DefId(i as u32)).then(|| &cx.defs[i]) {
            Some(Some(Def::Fn(f))) => f.body.locals.iter().map(|l| l.ty).collect(),
            _ => vec![],
        })
        .collect();
    let copy: Vec<Vec<bool>> = local_tys
        .iter()
        .map(|tys| tys.iter().map(|&t| cx.is_copy(t)).collect())
        .collect();
    let promise: Vec<Vec<bool>> = local_tys
        .iter()
        .map(|tys| {
            tys.iter()
                .map(|&t| matches!(cx.ty.kind(t), TyKind::Promise(..)))
                .collect()
        })
        .collect();
    let shared: Vec<Vec<bool>> = local_tys
        .into_iter()
        .map(|tys| tys.into_iter().map(|t| cx.is_shared_value(t)).collect())
        .collect();
    let mut assigned = Assigned::default();
    let (writers, own_writers) = writers(cx, &escaping, &mut assigned);
    let (kept, keeps) = kept::kept_captures(cx, &escaping, &captures);
    // The variables only a closure created inside an escaping closure assigns: a cell the
    // enclosing function makes for them is checked below (`unshareable`).
    let nested_only: FxHashSet<LocalId> = writers
        .iter()
        .flat_map(|(c, a)| a.difference(&own_writers[c]).copied())
        .collect();
    let async_captured = async_captured(cx);
    let generators: FxHashMap<DefId, bool> = escaping
        .iter()
        .filter_map(|&d| match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) if f.is_generator || f.shares_captures => Some((d, f.is_generator)),
            _ => None,
        })
        .collect();
    let mut all = vec![];
    let mut nested = vec![];
    let (per_iteration, own_in_step) = per_iteration(cx);
    let mut out = Outcome {
        per_iteration,
        ..Outcome::default()
    };
    let once = (&async_captured, &out.per_iteration);
    let cells = kept::rerun_cells(cx, &captures, &keeps, once, &mut assigned);
    let mut unshared = vec![];
    // What each function's check reads of the `Ctx`, gathered here: the checks themselves run
    // on several threads (`crate::par`) and only read the HIR and these tables.
    let held = |c: DefId| cx.try_fn(c).is_some_and(|i| !i.escaping);
    let mut weight = 0;
    // The unit's bodies (`crate::units`): a finished unit's moves were checked with it.
    let inputs: Vec<FnInput> = (unit.into_iter())
        .filter_map(|i| {
            let Some(Def::Fn(f)) = &cx.defs[i] else {
                return None;
            };
            let def = DefId(i as u32);
            let info = cx.try_fn(def);
            weight += f.body.locals.len() + f.body.block.stmts.len();
            Some(FnInput {
                def,
                f,
                soft: info
                    .map(|info| info.soft_moves.iter().copied().collect())
                    .unwrap_or_default(),
                using: info
                    .map(|info| {
                        let kinds = &info.local_kinds;
                        kinds.iter().map(|k| *k == LocalKind::Using).collect()
                    })
                    .unwrap_or_default(),
                held: crate::ownership::held_closures_by(&f.body.block, held),
                late: (f.body.locals.iter())
                    .map(|l| cx.late_consts.contains(&l.span))
                    .collect(),
            })
        })
        .collect();
    let shared_tables = Tables {
        captures: &captures,
        escaping: &escaping,
        writers: &writers,
        own_writers: &own_writers,
        kept: &kept,
        cells: &cells,
        generators: &generators,
        nested_only: &nested_only,
        per_iteration: &out.per_iteration,
        own_in_step: &own_in_step,
        async_captured: &async_captured,
        shared: &shared,
        copy: &copy,
        promise: &promise,
        never,
    };
    let checked = crate::par::map(&inputs, weight, |input| check_fn(&shared_tables, input));
    for (input, c) in inputs.iter().zip(checked) {
        let def = input.def;
        all.extend(c.errors);
        unshared.extend(c.unshared.into_iter().map(|l| (def, l)));
        // The closure that captured the variable is reported for it: its creator's use of the
        // variable after moving it into the closure is no second error.
        let closure = cx.def_spans.get(def.0 as usize).copied();
        nested.extend(c.nested.into_iter().map(|(name, at)| (name, at, closure)));
        if !c.reused.is_empty() {
            out.reused.insert(def, c.reused);
        }
        if !c.boxed.is_empty() {
            out.boxed.insert(def, c.boxed);
        }
    }
    drop(inputs);
    // A closure, stored or called on the spot, that assigns a variable bound by reference
    // into an element: the variable lives in a cell (`elements`, #799).
    elements::box_element_writes(cx, (&shared, &copy), &async_captured, &mut out, &mut all);
    for (name, at, closure) in nested {
        // Nor is moving the promise out of the closure that captured it (`ownership::validate`).
        let moved_out = format!("cannot move captured variable `{name}` out of the closure");
        cx.diags.retain(|d| {
            !(d.message == moved_out && d.labels.first().is_some_and(|l| l.span == at))
        });
        if let Some(span) = closure {
            cx.reported_captures.push((name, span));
        }
    }
    if !unshared.is_empty() {
        crate::ownership::unshareable_nested(cx, &unshared, &writers, &own_writers);
    }
    all.retain(|d| !follows_capture_error(cx, d));
    let mut seen = FxHashSet::default();
    for d in all {
        let key = (d.labels[0].span.lo, d.labels[0].span.hi, d.message.clone());
        if seen.insert(key) {
            cx.error(d);
        }
    }
    out
}

/// Per escaping closure: the enclosing variables it captures by value and assigns, itself or
/// through a closure created in it (#904: `() => { const g = () => { last = v; }; g(); }`
/// assigns `last` too). The second map holds those the closure assigns itself.
type Writers = FxHashMap<DefId, FxHashSet<LocalId>>;
fn writers(
    cx: &mut Ctx,
    escaping: &FxHashSet<DefId>,
    assigned: &mut Assigned,
) -> (Writers, Writers) {
    let (mut all, mut own) = (FxHashMap::default(), FxHashMap::default());
    for &c in escaping {
        let mine = assigned.of(cx, c);
        let itself = assigned.direct.get(&c).cloned().unwrap_or_default();
        let (mut a, mut o) = (FxHashSet::default(), FxHashSet::default());
        if let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] {
            for cap in f.captures.iter().filter(|cap| mine.contains(&cap.inner)) {
                a.insert(cap.outer);
                if itself.contains(&cap.inner) {
                    o.insert(cap.outer);
                }
            }
        }
        all.insert(c, a);
        own.insert(c, o);
    }
    (all, own)
}

/// The locals each function assigns ([`assigned_locals`]), as asked for so far.
#[derive(Default)]
struct Assigned {
    memo: FxHashMap<DefId, FxHashSet<LocalId>>,
    direct: FxHashMap<DefId, FxHashSet<LocalId>>,
}

impl Assigned {
    fn of(&mut self, cx: &mut Ctx, d: DefId) -> FxHashSet<LocalId> {
        assigned_locals(cx, d, &mut self.memo, &mut self.direct)
    }
}

/// The local that a write to `place` changes the value of: itself, or a tuple in it, whose elements
/// are the variable's own (a write into an object or array changes what the variable refers to).
fn written_local(cx: &Ctx, place: &crate::hir::Expr) -> Option<LocalId> {
    use crate::hir::ExprKind as E;
    match &place.kind {
        E::Local(l, _) => Some(*l),
        E::Field { base, .. } | E::Index { base, .. }
            if matches!(cx.ty.kind(base.ty), TyKind::Tuple(_)) =>
        {
            written_local(cx, base)
        }
        // A narrowed one.
        E::UnwrapSome(base, _) | E::UnwrapVariant { expr: base, .. } | E::Downcast(base) => {
            written_local(cx, base)
        }
        _ => None,
    }
}

/// The locals of function `d` it assigns, itself or through the closures created in it (which
/// assign their captures of them), memoized in `memo`; those it assigns itself go to `direct`.
fn assigned_locals(
    cx: &mut Ctx,
    d: DefId,
    memo: &mut FxHashMap<DefId, FxHashSet<LocalId>>,
    direct: &mut FxHashMap<DefId, FxHashSet<LocalId>>,
) -> FxHashSet<LocalId> {
    if let Some(s) = memo.get(&d) {
        return s.clone();
    }
    // A closure is created once, inside its enclosing function: no cycle (the empty entry
    // guards against a malformed one).
    memo.insert(d, FxHashSet::default());
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return FxHashSet::default();
    };
    let mut assigned = FxHashSet::default();
    let mut closures = vec![];
    crate::visit::exprs(&f.body.block, &mut |e: &crate::hir::Expr| {
        use crate::hir::ExprKind as E;
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                assigned.extend(written_local(cx, place));
            }
            E::Closure(c) => closures.push(*c),
            _ => {}
        }
    });
    direct.insert(d, assigned.clone());
    for c in closures {
        let inner = assigned_locals(cx, c, memo, direct);
        if inner.is_empty() {
            continue;
        }
        if let Some(Def::Fn(cf)) = &cx.defs[c.0 as usize] {
            assigned.extend(
                cf.captures
                    .iter()
                    .filter(|cap| inner.contains(&cap.inner))
                    .map(|cap| cap.outer),
            );
        }
    }
    memo.insert(d, assigned.clone());
    assigned
}

/// The `for (let …)` variables of each function ([`Outcome::per_iteration`]): JS copies every
/// variable the head declares into each iteration, whether the update assigns it or not. A
/// `for` loop with a `let` head is a block of the `let`s and a `while` with the update as its
/// step, both spanning the whole loop (`crate::body::loops`); a block written as such ends
/// with its closing brace, so it never spans the same code as the `while` it holds.
///
/// The second set has the names a pattern in the head binds (`let [i, j] = …`) too.
fn per_iteration(cx: &mut Ctx) -> (Vars, Vars) {
    use crate::visit_ref::Visit;
    struct ForHeads(Vec<LocalId>, Vec<LocalId>);
    impl Visit for ForHeads {
        fn stmt(&mut self, s: &Stmt) {
            let StmtKind::Block(b) = &s.kind else {
                return;
            };
            let Some((last, head)) = b.stmts.split_last() else {
                return;
            };
            if !matches!(last.kind, StmtKind::While { .. }) || last.span != b.span {
                return;
            }
            for s in head {
                match &s.kind {
                    StmtKind::Let { local, .. } => self.0.push(*local),
                    StmtKind::LetPat { pat, .. } => bound_names(pat, &mut self.1),
                    _ => {}
                }
            }
        }
    }
    let (mut out, mut all) = (Vars::default(), Vars::default());
    for i in cx.unit_defs() {
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let mut heads = ForHeads(vec![], vec![]);
        crate::visit_ref::block(&f.body.block, &mut heads);
        let of = |l: LocalId| (DefId(i as u32), l);
        all.extend(heads.0.iter().chain(&heads.1).map(|l| of(*l)));
        out.extend(heads.0.into_iter().map(of));
    }
    (out, all)
}

/// The variables pattern `p` binds.
fn bound_names(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Array { elems, rest } => {
            elems.iter().for_each(|x| bound_names(x, out));
            out.extend(*rest);
        }
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|x| bound_names(x, out))
        }
        PatKind::Adt { fields } => fields.iter().for_each(|(_, x)| bound_names(x, out)),
        PatKind::Some(x) => bound_names(x, out),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
    }
}

/// `(function, local)` pairs captured by an async closure that may run on another thread: such
/// a variable keeps its own value per closure (cells are not atomic). A local async closure
/// (`FnDef::shares_captures`, `crate::ownership::local_async`) and a generator closure's
/// generators stay on the task that creates them, so their captures may live in cells.
pub(crate) fn async_captured(cx: &mut Ctx) -> FxHashSet<(DefId, LocalId)> {
    let mut out = FxHashSet::default();
    for i in cx.unit_defs() {
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let mut closures = vec![];
        crate::visit::exprs(&f.body.block, &mut |e: &crate::hir::Expr| {
            if let crate::hir::ExprKind::Closure(c) = e.kind {
                closures.push(c);
            }
        });
        for c in closures {
            if let Some(Def::Fn(cf)) = &cx.defs[c.0 as usize] {
                if cf.is_async && !cf.is_generator && !cf.shares_captures {
                    let d = DefId(i as u32);
                    out.extend(cf.captures.iter().map(|cap| (d, cap.outer)));
                }
            }
        }
    }
    out
}

impl Moves<'_> {
    /// A use of `path` of local `l`; `closure`: the move is an escaping closure's capture.
    fn use_path(
        &mut self,
        l: LocalId,
        path: &[u32],
        mode: UseMode,
        span: Span,
        st: &mut Flow,
        closure: bool,
    ) {
        let Some(s) = st else { return };
        let i = l.0 as usize;
        if self.watch_cell(s, i, closure) {
            s.clear(i);
        }
        if s.overlaps(i, path) {
            // Every move that may have happened is blamed: soft ones become shares; any other
            // makes this use an error.
            let sites = s.moved_at(i);
            let hard = sites.iter().find(|(_, kind)| *kind != MoveKind::Soft);
            if self.report {
                match hard {
                    None if !sites.is_empty() => {
                        self.reused.extend(sites.iter().map(|(at, _)| (*at, l)));
                    }
                    _ => {
                        let d = self.moved_error(i, hard.copied(), span);
                        self.errors.push(d);
                    }
                }
            }
            s.clear(i);
        } else if s.is_uninit(i) && self.capturing && self.late[i] {
            // Captured before it is assigned (`body::late_consts`): the closure and this
            // function share the variable, which this function assigns afterwards.
            self.late_capture(l, span);
        } else if s.is_uninit(i) {
            if self.report {
                let name = &self.locals[i].name;
                self.errors.push(Diagnostic::error(
                    format!("use of possibly uninitialized variable `{name}`"),
                    span,
                ));
            }
            s.set_uninit(i, false);
        }
        if mode == UseMode::Move {
            self.check_using_move(i, span);
            if path.is_empty() {
                s.escape_holder(i);
            }
            let kind = if closure {
                MoveKind::Closure
            } else if self.soft.contains(&span) {
                MoveKind::Soft
            } else {
                MoveKind::Plain
            };
            s.mark_moved(i, path, span, kind);
        }
    }

    /// Local `l` is assigned (or modified by a closure): an error once an escaping closure has
    /// captured it by value, since the closure would keep seeing the old value (JS closures see
    /// the variable itself).
    fn assigned(&mut self, l: LocalId, span: Span, st: &mut Flow) {
        let Some(s) = st else { return };
        let i = l.0 as usize;
        let Some(at) = s.captured(i).map(|c| c.at) else {
            return;
        };
        if self.in_step && self.per_iteration[i] {
            s.forget_captured(i);
            return;
        }
        if self.boxable[i] {
            // The closure and this function see one variable: it lives in a shared cell.
            self.boxed.insert(l);
            return;
        }
        s.forget_captured(i);
        if !self.report || self.late[i] {
            return; // a late `const`: reported where it is captured (`late_capture`)
        }
        let name = &self.locals[i].name;
        self.errors.push(
            Diagnostic::error(
                format!("cannot assign to `{name}` after a stored closure captured it"),
                span,
            )
            .with_label(at, "captured here")
            .with_note(format!(
                "the closure keeps its own copy of `{name}` and would not see the new value; assign `{name}` before creating the closure, use a separate variable, or share it with `shared(...)`"
            )),
        );
    }

    /// An escaping closure created here assigns `l`, a variable this closure captured (#904):
    /// it lives in a cell, or, when it cannot, that is an error.
    fn nested_writes(&mut self, l: LocalId, span: Span) {
        let i = l.0 as usize;
        if self.boxable[i] {
            self.boxed.insert(l);
            return;
        }
        if !self.report {
            return;
        }
        use crate::ownership::Unshareable;
        let name = self.locals[i].name.clone();
        let why = match self.threaded[i] {
            true => Unshareable::Threaded,
            false => Unshareable::Promise,
        };
        self.errors.push(
            Diagnostic::error(
                format!("`{name}` {}", crate::ownership::NESTED_ASSIGN),
                span,
            )
            .with_note(crate::ownership::unshareable_note(&name, why)),
        );
        self.nested.push((name, span));
    }

    /// A use of local `i` (by this function, or a capture by a closure: `closure`) while an
    /// escaping closure that assigns it holds it: the variable needs a shared cell. Returns
    /// whether it is (now) boxed, so a move into that closure is no move.
    fn watch_cell(&mut self, s: &mut State, i: usize, closure: bool) -> bool {
        let l = LocalId(i as u32);
        if s.closure_writes(i) && self.boxable[i] && !closure {
            self.boxed.insert(l);
        }
        self.boxed.contains(&l)
    }

    /// A generator closure (`generator`) or a local async closure created here assigns
    /// enclosing variable `l` (module docs of `crate::ownership::cells`): it lives in a cell,
    /// or, when it cannot, that is an error.
    fn generator_writes(&mut self, l: LocalId, span: Span, generator: bool) {
        let i = l.0 as usize;
        if self.boxable[i] {
            self.boxed.insert(l);
            return;
        }
        if !self.report {
            return;
        }
        let name = &self.locals[i].name;
        let (what, calls) = match generator {
            true => ("a generator function expression", "the generators"),
            false => ("an async closure", "the closure's calls"),
        };
        self.errors.push(
            Diagnostic::error(format!("{what} cannot change `{name}` here"), span).with_note(
                format!(
                    "TypeScript allows this; Velt doesn't because `{name}` is also captured by an async closure that may run on another thread (or holds a promise), so it cannot be shared with {calls}; share the value with `shared`: `const {name} = shared(...)` and `{name}.add(n)` / `{name}.set(v)`, or pass it in as a parameter"
                ),
            ),
        );
    }

    fn moved_error(&self, i: usize, moved_at: Option<(Span, MoveKind)>, span: Span) -> Diagnostic {
        let name = &self.locals[i].name;
        let d = Diagnostic::error(format!("use of moved value `{name}`"), span);
        if self.promise.get(i).copied().unwrap_or(false) {
            let d = match moved_at {
                Some((at, _)) => d.with_label(at, "the promise moved here"),
                None => d,
            };
            return d.with_note(format!(
                "a promise passed to a spawned call moves to the new task; to await it here too, pass the task another holder of it: `const q = {name};` and `spawn(f(q))`"
            ));
        }
        match moved_at {
            Some((at, MoveKind::Closure)) => d.with_label(at, "value moved into closure here").with_note(format!(
                "`{name}` was moved into a closure that is stored or returned; use `shared({name})` to share it, or `{name}.clone()` to give the closure its own copy"
            )),
            Some((at, _)) => d.with_label(at, "value moved here").with_note(format!(
                "`{name}` has a type that is not Copy; use it before moving it, pass it to a function instead (a borrow), or move a copy: `{name}.clone()`"
            )),
            None => d,
        }
    }

    /// Moving out of a `using` local is an error, except the `await using` cleanup call, which
    /// carries the span of the declared name (`crate::body::using`), and soft moves (an async
    /// call's receiver or argument: a clone when the place is used again, as the cleanup does).
    fn check_using_move(&mut self, i: usize, span: Span) {
        let local = &self.locals[i];
        let using = self.using.get(i).copied().unwrap_or(false);
        if !self.report || !using || span == local.span || self.soft.contains(&span) {
            return;
        }
        let name = &local.name;
        self.errors.push(
            Diagnostic::error(format!("cannot move `{name}` out of its `using` declaration"), span)
                .with_label(local.span, "declared with `using` here")
                .with_note(format!(
                    "`{name}` is disposed at the end of its block; pass it to a function that borrows it, or declare it with `const` to hand it over"
                )),
        );
    }

    fn init_local(l: LocalId, st: &mut Flow) {
        if let Some(s) = st {
            s.reinit(l.0 as usize, &[]);
        }
    }

    fn init_pat(p: &Pat, st: &mut Flow) {
        match &p.kind {
            PatKind::Binding(l, _) => Self::init_local(*l, st),
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|x| Self::init_pat(x, st));
                if let Some(l) = rest {
                    Self::init_local(*l, st);
                }
            }
            PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                ps.iter().for_each(|x| Self::init_pat(x, st))
            }
            PatKind::Adt { fields } => fields.iter().for_each(|(_, x)| Self::init_pat(x, st)),
            PatKind::Some(x) => Self::init_pat(x, st),
            PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
        }
    }

    fn block(&mut self, b: &Block, st: &mut Flow) {
        let lets: Vec<usize> = b
            .stmts
            .iter()
            .filter_map(|s| match s.kind {
                StmtKind::Let { local, .. } => Some(local.0 as usize),
                _ => None,
            })
            .collect();
        self.open.push(lets);
        for s in &b.stmts {
            self.stmt(s, st);
        }
        if let Some(v) = &b.value {
            self.expr(v, st);
        }
        let lets = self.open.pop().unwrap_or_default();
        if let Some(s) = st {
            for l in lets {
                s.drop_holder(l);
                s.forget(l);
            }
        }
    }

    fn stmt(&mut self, s: &Stmt, st: &mut Flow) {
        match &s.kind {
            StmtKind::Let { local, init } => self.let_stmt(*local, init.as_ref(), st),
            StmtKind::LetPat { pat, init } => {
                self.expr(init, st);
                Self::init_pat(pat, st);
            }
            StmtKind::Expr(e) => self.expr(e, st),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e, st);
                }
                self.leave_return(st);
            }
            StmtKind::If { cond, then, els } => {
                self.expr(cond, st);
                let mut other = st.clone();
                self.block(then, st);
                if let Some(b) = els {
                    self.block(b, &mut other);
                }
                *st = join(st.take(), other);
            }
            StmtKind::While { .. } | StmtKind::ForOf { .. } => self.loop_stmt(s, st),
            StmtKind::Try {
                body,
                catch,
                finally,
            } => self.try_stmt(body, catch.as_ref(), finally.as_ref(), st),
            StmtKind::Break(label) => self.jump(label.as_deref(), true, st),
            StmtKind::Continue(label) => self.jump(label.as_deref(), false, st),
            StmtKind::Block(b) => self.block(b, st),
        }
    }

    fn let_stmt(&mut self, local: LocalId, init: Option<&crate::hir::Expr>, st: &mut Flow) {
        match init {
            Some(e) => {
                self.holder = Some(local);
                self.expr(e, st);
                self.holder = None;
                Self::init_local(local, st);
            }
            None => {
                if let Some(s) = st {
                    let i = local.0 as usize;
                    s.clear(i);
                    s.set_uninit(i, true);
                }
            }
        }
    }
}

/// Does block `b` create an escaping closure?
fn creates_escaping(b: &crate::hir::Block, escaping: &FxHashSet<DefId>) -> bool {
    let mut found = false;
    crate::visit_ref::exprs(b, &mut |e: &crate::hir::Expr| {
        if let crate::hir::ExprKind::Closure(c) = e.kind {
            found |= escaping.contains(&c);
        }
    });
    found
}

/// A "use of moved value `x`" whose move is into a closure already reported for modifying the
/// captured `x` (`ownership::local_async`): the first error says it all.
fn follows_capture_error(cx: &Ctx, d: &Diagnostic) -> bool {
    let Some(name) = d
        .message
        .strip_prefix("use of moved value `")
        .and_then(|r| r.strip_suffix('`'))
    else {
        return false;
    };
    d.labels.iter().skip(1).any(|l| {
        cx.reported_captures.iter().any(|(n, span)| {
            n == name && l.span.file == span.file && span.lo <= l.span.lo && l.span.lo < span.hi
        })
    })
}
