//! What a call can store (#1527, index_order.rs): an element read holds its base against an
//! index only when the code the index runs can store into a link of the base's place. Each
//! function's writes are summarized once for the program, with what the functions it calls
//! write: the module globals it assigns, the fields it assigns (by the root of a class
//! hierarchy, as `AssignedFields` keys them), whether it stores into an element of an array, and
//! `all` when it may run code not known here (a call through a function value, an interface or
//! a virtual slot, `any`, an `await`, which lets other tasks run, or a nested function that
//! assigns a variable it captured). A function that only counts calls (`calls++`) or computes a
//! value stores into no array's place. The hook methods the generated code calls with no call
//! in the program's own code (`[Symbol.dispose]` when a value is dropped, `toString`, `toJSON`,
//! the inspect hook when a value is turned into text) may run in any code: what they store is
//! added to what every piece of code may store.
//!
//! Whether a call assigns a variable of the program (`FnLower::variable_writes`) is summarized
//! apart: there an arrow a module's `const` holds is known as a function is, and what std keeps
//! for a thread (the state of stdout) is no variable.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, AdtKind, Intrinsic, TyKind};

use super::index_order::root_of;
use super::module_state::{reassigned_slots, walk_expr_writes, walk_writes};
use super::FnLower;

/// What evaluating some code may store.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Writes {
    /// Anything: code not known here may run.
    pub(super) all: bool,
    /// An element of some array.
    pub(super) element: bool,
    /// A field known only by its key at run time, or of a value that is not an object type.
    pub(super) any_field: bool,
    /// Module globals assigned as a whole.
    pub(super) globals: FxHashSet<hir::DefId>,
    /// Fields assigned: the definition (a class hierarchy's root) and the field's index.
    pub(super) fields: FxHashSet<(hir::DefId, u32)>,
}

/// What the writes of some code are asked for.
#[derive(Clone, Copy)]
enum Asked<'a> {
    /// Whether it may store into a place, or let other code run that does.
    Places,
    /// Whether it may assign a variable of the program (`FnLower::variable_writes`), with the
    /// module variables some code assigns as a whole.
    Variables(&'a FxHashSet<hir::DefId>),
}

impl Writes {
    /// Add what `o` may store; whether that changed anything.
    fn add(&mut self, o: &Writes) -> bool {
        if self.all {
            return false;
        }
        if o.all {
            *self = Writes {
                all: true,
                ..Writes::default()
            };
            return true;
        }
        let before = (
            self.element,
            self.any_field,
            self.globals.len(),
            self.fields.len(),
        );
        self.element |= o.element;
        self.any_field |= o.any_field;
        self.globals.extend(o.globals.iter().copied());
        self.fields.extend(o.fields.iter().copied());
        before
            != (
                self.element,
                self.any_field,
                self.globals.len(),
                self.fields.len(),
            )
    }

    /// The direct writes of the expression `e` (not into its children), and the functions it
    /// calls into `calls`; `captures`: the variables of an enclosing function it captured;
    /// `asked`: what the writes are asked for.
    fn direct(
        &mut self,
        (hir, asked): (&hir::Program, Asked<'_>),
        e: &hir::Expr,
        captures: &[hir::LocalId],
        calls: &mut Vec<hir::DefId>,
    ) {
        use hir::ExprKind as H;
        match &e.kind {
            H::Assign { place, .. } | H::CompoundAssign { place, .. } => {
                self.place(hir, place, captures)
            }
            // A constructor's body and field initializers: whatever they run.
            H::New { .. } => self.all = true,
            H::Call { callee, args } => match callee {
                hir::Callee::Def(d, _) => match hir.def(*d) {
                    hir::Def::Fn(_) => calls.push(*d),
                    // The runtime's functions change arrays and objects in place only, through
                    // the pointers they are given.
                    _ => {
                        self.element = true;
                        self.any_field = true;
                    }
                },
                // A thread's own value or an atomic one is no variable, and what the old value's
                // disposal stores is a hook's.
                hir::Callee::Intrinsic(Intrinsic::ThreadLocalSet | Intrinsic::SharedSet)
                    if matches!(asked, Asked::Variables(_)) => {}
                hir::Callee::Intrinsic(i) => self.intrinsic(*i, args),
                hir::Callee::Indirect(f) => match const_arrow(hir, asked, f) {
                    Some(d) => calls.push(d),
                    None => self.all = true,
                },
                _ => self.all = true,
            },
            H::Await(_) => self.all = true,
            _ => {}
        }
    }

    /// A call of the intrinsic `i` with `args`: one that runs code (a generator resumed, a
    /// callback it calls) may store anything; one that changes a place it is passed (`pop`,
    /// `swap`, `remove` on an array) stores into that place's elements or fields.
    fn intrinsic(&mut self, i: Intrinsic, args: &[hir::Expr]) {
        use Intrinsic as I;
        let runs = matches!(
            i,
            I::SharedSet
                | I::ThreadLocalSet
                | I::MutexWith
                | I::LockRead
                | I::Attempt
                | I::Yield
                | I::YieldNow
                | I::YieldDelegate
                | I::GeneratorResume
                | I::GeneratorResumeWith
                | I::GeneratorThrow
                | I::GeneratorReturn
                | I::AsyncGeneratorResume
                | I::AsyncGeneratorReturn
                | I::AsyncGeneratorDispose
        );
        if runs || velt_sema::effects::runs_user_code(i) {
            self.all = true;
        } else if i == I::KeyWrite {
            self.any_field = true;
        } else if i == I::ArraySetLen || args.iter().any(velt_sema::effects::writes_place) {
            self.element = true;
            self.any_field = true;
        }
    }

    /// A store into `place`.
    fn place(&mut self, hir: &hir::Program, place: &hir::Expr, captures: &[hir::LocalId]) {
        use hir::ExprKind as H;
        let mut p = place;
        while let H::UnwrapSome(x, _) | H::UnwrapVariant { expr: x, .. } | H::Downcast(x) = &p.kind
        {
            p = x;
        }
        match &p.kind {
            H::Global(d) => {
                self.globals.insert(*d);
            }
            H::Local(l, _) => self.all |= captures.contains(l),
            H::Field { base, index, .. } => match hir.types.kind(base.ty) {
                TyKind::Adt(d, _) if !matches!(hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Anon) =>
                {
                    self.fields.insert((root_of(hir, *d), *index));
                }
                _ => self.any_field = true,
            },
            H::Index { .. } => self.element = true,
            _ => self.all = true,
        }
    }
}

/// The closure a module's variable holds (`const next = (i: number) => …`), where `f` reads one
/// nothing assigns: a call of it runs that body as a function's does.
fn const_arrow(hir: &hir::Program, asked: Asked<'_>, f: &hir::Expr) -> Option<hir::DefId> {
    let (Asked::Variables(assigned), hir::ExprKind::Global(d)) = (asked, &f.kind) else {
        return None;
    };
    match hir.def(*d) {
        hir::Def::Global(g) if !assigned.contains(d) => match g.init.kind {
            hir::ExprKind::Closure(c) => Some(c),
            _ => None,
        },
        _ => None,
    }
}

/// What each function may store, with what the functions it calls store (a fixpoint over the
/// call graph, so recursion is covered), and what the hook methods store together.
#[derive(PartialEq, Eq)]
pub(super) struct FnWrites {
    places: Summary,
    /// The same asked for the variables of the program only ([`Asked::Variables`]), with the ones
    /// of modules assigned as a whole.
    variables: Summary,
    assigned: FxHashSet<hir::DefId>,
}

/// [`FnWrites`] for one question.
#[derive(PartialEq, Eq)]
struct Summary {
    fns: FxHashMap<hir::DefId, Writes>,
    hooks: Writes,
}

/// [`FnWrites`] of the program.
pub(super) fn fn_writes(hir: &hir::Program) -> FnWrites {
    let assigned = reassigned_slots(hir);
    FnWrites {
        places: summary(hir, Asked::Places),
        variables: summary(hir, Asked::Variables(&assigned)),
        assigned,
    }
}

fn summary(hir: &hir::Program, asked: Asked<'_>) -> Summary {
    let mut writes: FxHashMap<hir::DefId, Writes> = FxHashMap::default();
    let mut calls: FxHashMap<hir::DefId, Vec<hir::DefId>> = FxHashMap::default();
    let captures = |d: hir::DefId| -> Vec<hir::LocalId> {
        match hir.def(d) {
            hir::Def::Fn(f) => f.captures.iter().map(|c| c.inner).collect(),
            _ => vec![],
        }
    };
    let mut caps: FxHashMap<hir::DefId, Vec<hir::LocalId>> = FxHashMap::default();
    walk_writes(hir, &mut |d, e| {
        let c = caps.entry(d).or_insert_with(|| captures(d));
        let w = writes.entry(d).or_default();
        w.direct((hir, asked), e, c, calls.entry(d).or_default());
    });
    for cs in calls.values_mut() {
        cs.sort_unstable();
        cs.dedup();
    }
    let mut changed = true;
    while changed {
        changed = false;
        for (d, cs) in &calls {
            let mut acc = writes.remove(d).unwrap_or_default();
            for c in cs {
                if let Some(cw) = writes.get(c) {
                    changed |= acc.add(cw);
                }
            }
            writes.insert(*d, acc);
        }
    }
    let mut hooks = Writes::default();
    for d in &hir.defs {
        if let hir::Def::Adt(a) = d {
            let std = a
                .name
                .starts_with(velt_common::std_modules::CANONICAL_PREFIX);
            for h in [a.dispose, a.to_string, a.to_json, a.inspect]
                .into_iter()
                .flatten()
            {
                // Std's inspect methods print what a value holds, by its own inspect methods, and
                // assign no variable of the program.
                if matches!(asked, Asked::Variables(_)) && std && a.inspect == Some(h) {
                    continue;
                }
                if let Some(w) = writes.get(&h) {
                    hooks.add(w);
                }
            }
        }
    }
    Summary { fns: writes, hooks }
}

impl FnLower<'_, '_> {
    /// What evaluating `e` may store (its own assignments to variables of this function aside:
    /// `index_base` looks at those itself).
    pub(super) fn writes_of(&mut self, e: &hir::Expr) -> Writes {
        self.writes_with(e, false)
    }

    /// What evaluating `e` may store in variables of the program, as [`writes_of`]: a call of a
    /// `const` that holds a closure of this function (`const next = () => …`) stores what the
    /// closure's body does.
    ///
    /// [`writes_of`]: Self::writes_of
    pub(super) fn variable_writes(&mut self, e: &hir::Expr) -> Writes {
        self.writes_with(e, true)
    }

    /// `const f = () => …`: calls of `f` run that closure (`variable_writes`).
    pub(super) fn note_const_closure(&mut self, l: hir::LocalId, init: &hir::Expr) {
        // A variable of an initializer is declared where it is bound, after this.
        let fixed = !self.init_local(l) && self.info[l.0 as usize].fixed;
        if let (hir::ExprKind::Closure(d), true) = (&init.kind, fixed) {
            self.const_closures.insert(l, *d);
        }
    }

    fn writes_with(&mut self, e: &hir::Expr, variables: bool) -> Writes {
        let hir = self.cx.hir;
        let mut w = Writes::default();
        // A field read of a proxy, or an element read of an array view, may run any code.
        if self.reads_may_run_code() {
            w.all = true;
            return w;
        }
        let table = self.cx.fn_writes.get_or_insert_with(|| fn_writes(hir));
        let (summary, asked) = match variables {
            false => (&table.places, Asked::Places),
            true => (&table.variables, Asked::Variables(&table.assigned)),
        };
        let mut calls = vec![];
        walk_expr_writes(e, &mut |x| {
            let known = match &x.kind {
                hir::ExprKind::Call {
                    callee: hir::Callee::Indirect(f),
                    ..
                } if variables => match f.kind {
                    hir::ExprKind::Local(l, _) => self.const_closures.get(&l),
                    _ => None,
                },
                _ => None,
            };
            match known {
                Some(&d) => calls.push(d),
                None => w.direct((hir, asked), x, &[], &mut calls),
            }
        });
        for c in calls {
            if let Some(cw) = summary.fns.get(&c) {
                w.add(cw);
            }
        }
        w.add(&summary.hooks);
        w
    }
}
