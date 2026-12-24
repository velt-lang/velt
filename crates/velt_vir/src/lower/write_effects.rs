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
//! apart: there an arrow a module's `const` holds, itself or in an object literal only read by its
//! fields, is known as a function is, and what std keeps for a thread (the state of stdout) is no
//! variable.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, AdtKind, Intrinsic, TyKind};

use super::index_order::root_of;
use super::module_state::{
    reassigned_slots, walk_block_all, walk_expr_all, walk_expr_writes, walk_writes,
};
use super::record::{self, Said, Say};
use super::whole::Whole;
use super::FnLower;

impl Say for Writes {
    fn say(&self) -> Said {
        let mut globals: Vec<_> = self.globals.iter().collect();
        globals.sort_by_key(|d| d.0);
        let mut fields: Vec<_> = self.fields.iter().collect();
        fields.sort_by_key(|(d, i)| (d.0, *i));
        let known = (self.all, self.element, self.any_field);
        Said::List(vec![known.say(), globals.say(), fields.say()])
    }
}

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
    /// Whether it may assign a variable of the program (`FnLower::variable_writes`).
    Variables(&'a Fixed),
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
        (hir, asked): (Whole<'_>, Asked<'_>),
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
                hir::Callee::Indirect(f) => {
                    let known = match asked {
                        Asked::Variables(fixed) => fixed.called(hir, f),
                        Asked::Places => None,
                    };
                    match known {
                        Some(d) => calls.push(d),
                        None => self.all = true,
                    }
                }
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
                | I::GeneratorDispose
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
    fn place(&mut self, hir: Whole<'_>, place: &hir::Expr, captures: &[hir::LocalId]) {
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
            H::Field { base, index, .. } => match hir.types().kind(base.ty) {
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

/// A module variable, or a field reached from it by field reads (`ops.math.next`).
type Path = (hir::DefId, Vec<u32>);

/// The path `e` reads.
fn path(e: &hir::Expr) -> Option<Path> {
    match &e.kind {
        hir::ExprKind::Global(d) => Some((*d, vec![])),
        hir::ExprKind::Field { base, index, .. } => {
            let (d, mut fields) = path(base)?;
            fields.push(*index);
            Some((d, fields))
        }
        _ => None,
    }
}

/// What tells which function a call through a module variable runs.
#[derive(Default, PartialEq, Eq)]
struct Fixed {
    /// The variables assigned as a whole somewhere.
    assigned: FxHashSet<hir::DefId>,
    /// The paths used otherwise than to read a field: another name may write into the object.
    given: FxHashSet<Path>,
}

impl Fixed {
    fn of(hir: Whole<'_>) -> Fixed {
        let mut uses = FxHashMap::default();
        for def in hir.all_defs() {
            let mut f = |e: &hir::Expr| other_uses(e, &mut uses);
            match def {
                hir::Def::Fn(d) => walk_block_all(&d.body.block, &mut f),
                hir::Def::Global(g) => walk_expr_all(&g.init, &mut f),
                hir::Def::Adt(a) => {
                    for x in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        walk_expr_all(x, &mut f);
                    }
                    for x in &a.inherited_inits {
                        walk_expr_all(&x.init, &mut f);
                    }
                }
                _ => {}
            }
        }
        Fixed {
            assigned: reassigned_slots(hir),
            given: (uses.into_iter().filter(|u| u.1 != 0))
                .map(|u| u.0)
                .collect(),
        }
    }

    /// The function a call of `f` runs, where `f` reads a module variable that holds an arrow
    /// (`const next = (i: number) => …`), or a field of the object literal one holds
    /// (`const ops = { next }`).
    fn called(&self, hir: Whole<'_>, f: &hir::Expr) -> Option<hir::DefId> {
        let mut at = f;
        // A constant initialized with another: each step goes to one written before.
        for _ in 0..8 {
            at = match &at.kind {
                hir::ExprKind::Closure(d) | hir::ExprKind::FnRef(d, _) => return Some(*d),
                // The same function, held twice.
                hir::ExprKind::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::Share),
                    args,
                } => args.first()?,
                _ => self.value(hir, at)?,
            };
        }
        None
    }

    /// The expression whose value `e` reads, where no code changes it.
    fn value<'h>(&self, hir: Whole<'h>, e: &hir::Expr) -> Option<&'h hir::Expr> {
        let (d, fields) = path(e)?;
        let hir::Def::Global(g) = hir.def(d) else {
            return None;
        };
        if self.assigned.contains(&d) {
            return None;
        }
        let mut at = &g.init;
        let mut object = (d, vec![]);
        for i in fields {
            let hir::ExprKind::AdtLit {
                fields,
                spread: None,
                ..
            } = &at.kind
            else {
                return None;
            };
            if self.given.contains(&object) {
                return None;
            }
            at = fields.get(i as usize)?;
            object.1.push(i);
        }
        Some(at)
    }
}

/// Count in `uses` the uses of each path in `e` (itself, not its parts) other than to read a
/// field: each use, less those as the object of a field that is read.
fn other_uses(e: &hir::Expr, uses: &mut FxHashMap<Path, i32>) {
    use hir::ExprKind as H;
    // The object of the field `e` is.
    let object = |e: &hir::Expr| match &e.kind {
        H::Field { base, mode, .. } if *mode != hir::UseMode::BorrowMut => path(base),
        _ => None,
    };
    if let H::Assign { place, .. } | H::CompoundAssign { place, .. } = &e.kind {
        if let Some(p) = object(place) {
            *uses.entry(p).or_default() += 1;
        }
    }
    if let Some(p) = path(e) {
        *uses.entry(p).or_default() += 1;
    }
    if let Some(p) = object(e) {
        *uses.entry(p).or_default() -= 1;
    }
}

/// What each function may store, with what the functions it calls store (a fixpoint over the
/// call graph, so recursion is covered), and what the hook methods store together.
#[derive(PartialEq, Eq)]
pub(super) struct FnWrites {
    places: Summary,
    /// The same asked for the variables of the program only ([`Asked::Variables`]).
    variables: Summary,
    fixed: Fixed,
}

/// [`FnWrites`] for one question.
#[derive(PartialEq, Eq)]
struct Summary {
    fns: FxHashMap<hir::DefId, Writes>,
    hooks: Writes,
}

/// [`FnWrites`] of the program.
pub(super) fn fn_writes(hir: Whole<'_>) -> FnWrites {
    let fixed = Fixed::of(hir);
    FnWrites {
        places: summary(hir, Asked::Places),
        variables: summary(hir, Asked::Variables(&fixed)),
        fixed,
    }
}

fn summary(hir: Whole<'_>, asked: Asked<'_>) -> Summary {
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
    for d in hir.all_defs() {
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
        let asked = match variables {
            false => Asked::Places,
            true => Asked::Variables(&table.fixed),
        };
        let mut calls = vec![];
        walk_expr_writes(e, &mut |x| {
            let known = match &x.kind {
                hir::ExprKind::Call {
                    callee: hir::Callee::Indirect(f),
                    ..
                } if variables => match f.kind {
                    hir::ExprKind::Local(l, _) => self.const_closures.get(&l),
                    _ => {
                        let called = || table.fixed.called(hir, f).say();
                        record::asked("called_fn", || f.span.say(), called);
                        None
                    }
                },
                _ => None,
            };
            match known {
                Some(&d) => calls.push(d),
                None => w.direct((hir, asked), x, &[], &mut calls),
            }
        });
        for c in calls {
            if let Some(cw) = self.cx.fn_writes_of(c, variables) {
                w.add(&cw);
            }
        }
        w.add(&self.cx.hook_writes(variables));
        w
    }
}

impl super::Cx<'_> {
    /// What a call of `d` may store, or assign of the program's variables (`variables`).
    pub(super) fn fn_writes_of(&mut self, d: hir::DefId, variables: bool) -> Option<Writes> {
        let what = match variables {
            false => "writes",
            true => "variable_writes",
        };
        super::record::answer(what, d, || {
            self.writes_table(variables).fns.get(&d).cloned()
        })
    }

    /// [`Self::fn_writes_of`] the hooks std's runtime calls.
    pub(super) fn hook_writes(&mut self, variables: bool) -> Writes {
        let what = match variables {
            false => "hook_writes",
            true => "variable_hook_writes",
        };
        super::record::answer(what, (), || self.writes_table(variables).hooks.clone())
    }

    fn writes_table(&mut self, variables: bool) -> &Summary {
        let hir = self.hir;
        let table = self.fn_writes.get_or_insert_with(|| fn_writes(hir));
        match variables {
            false => &table.places,
            true => &table.variables,
        }
    }
}
