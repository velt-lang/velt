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

use std::borrow::Cow;
use std::cell::OnceCell;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, AdtKind, Intrinsic, TyKind};

use super::index_order::root_of;
use super::module_state::{walk_expr_writes, walk_writes_of};
use super::record::{self, Said, Say};
use super::whole::Whole;
use super::FnLower;
use crate::lower::record::Overview;

mod called;

use called::{given_again, same_paths, Fixed, Target, Uses};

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

/// What an expression stores that depends on what is asked: whether code may store into a place, or
/// let other code run that does ([`FnWrites::places`]), or whether it may assign a variable of the
/// program ([`FnWrites::variables`]).
enum Apart<'e> {
    /// Nothing does: all is in the [`Writes`].
    No,
    /// A thread's own value or an atomic one: any place, and no variable. What the old value's
    /// disposal stores is a hook's.
    Set,
    /// A call of this function value: any place, and the variables the function assigns where it is
    /// known which one it is ([`Fixed::called`]).
    Calls(&'e hir::Expr),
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
    /// calls into `calls`; `captures`: the variables of an enclosing function it captured. What
    /// depends on what is asked is returned.
    fn direct<'e>(
        &mut self,
        hir: Whole<'_>,
        e: &'e hir::Expr,
        captures: &[hir::LocalId],
        calls: &mut Vec<hir::DefId>,
    ) -> Apart<'e> {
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
                hir::Callee::Intrinsic(Intrinsic::ThreadLocalSet | Intrinsic::SharedSet) => {
                    return Apart::Set
                }
                hir::Callee::Intrinsic(i) => self.intrinsic(*i, args),
                hir::Callee::Indirect(f) => return Apart::Calls(f),
                _ => self.all = true,
            },
            H::Await(_) => self.all = true,
            _ => {}
        }
        Apart::No
    }

    /// A call of the intrinsic `i` with `args`: one that runs code (a generator resumed, a
    /// callback it calls) may store anything; one that changes a place it is passed (`pop`,
    /// `swap`, `remove` on an array) stores into that place's elements or fields.
    fn intrinsic(&mut self, i: Intrinsic, args: &[hir::Expr]) {
        use Intrinsic as I;
        let runs = matches!(
            i,
            I::MutexWith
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

/// What each function may store, with what the functions it calls store (a fixpoint over the
/// call graph, so recursion is covered), and what the hook methods store together.
pub(super) struct FnWrites {
    places: Summary,
    /// The same asked for the variables of the program only ([`Apart`]).
    variables: Summary,
    fixed: Fixed,
    /// What each function says, where a later version may have others ([`fn_writes`]).
    own: FxHashMap<hir::DefId, Own>,
}

impl FnWrites {
    /// The answers that are others than `was` gave of the program before, each a function's
    /// ([`Cx::fn_writes_of`](super::Cx::fn_writes_of)); `None` when one is about the whole program.
    /// What `was` never looked at ([`Fixed::given`]) none of them rests on. That program had `defs` definitions.
    pub(super) fn changed(
        &self,
        was: &FnWrites,
        hir: Whole<'_>,
        defs: usize,
    ) -> Option<Vec<(hir::DefId, bool)>> {
        let own = |d: hir::DefId| d.0 as usize >= defs || matches!(hir.def(d), hir::Def::Absent);
        let others = |a: &FxHashSet<hir::DefId>, b: &FxHashSet<hir::DefId>| {
            a.symmetric_difference(b).any(|&d| !own(d))
        };
        let whole = self.places.hooks == was.places.hooks
            && self.variables.hooks == was.variables.hooks
            && self.places.own_hooks == was.places.own_hooks
            && !others(&self.fixed.assigned, &was.fixed.assigned)
            && (was.fixed.given.get()).is_none_or(|g| same_paths(g, self.fixed.given(hir), own));
        if !whole {
            return None;
        }
        let mut out = vec![];
        for (now, was, variables) in [
            (&self.places.fns, &was.places.fns, false),
            (&self.variables.fns, &was.variables.fns, true),
        ] {
            let gone = was.keys().filter(|d| !now.contains_key(d));
            let others = now.iter().filter(|(d, w)| was.get(d) != Some(w));
            out.extend(others.map(|(d, _)| (*d, variables)));
            out.extend(gone.map(|d| (*d, variables)));
        }
        Some(out)
    }
}

/// [`FnWrites`] for one question.
#[derive(PartialEq, Eq)]
struct Summary {
    fns: FxHashMap<hir::DefId, Writes>,
    hooks: Writes,
    /// The part of `hooks` that the program's own types have.
    own_hooks: Writes,
}

/// What one function's code (or a variable's initializer) says.
#[derive(Default, PartialEq, Eq)]
struct Own {
    writes: Writes,
    /// It may store into any place ([`Apart`]).
    any_place: bool,
    /// The functions it calls, in order of their numbers.
    calls: Vec<hir::DefId>,
    /// The function values it calls.
    targets: Vec<Target>,
    /// The module variables it assigns as a whole, as `module_state::reassigned_slots`.
    assigned: Vec<hir::DefId>,
    /// The functions the variable holds, by the fields that lead to each ([`Fixed::value`]).
    holds: Vec<(Vec<u32>, Target)>,
}

impl Own {
    /// Adds the functions `e` holds, the value at `path` of the variable.
    fn hold(&mut self, e: &hir::Expr, path: &mut Vec<u32>) {
        if let hir::ExprKind::AdtLit {
            fields,
            spread: None,
            ..
        } = &e.kind
        {
            for (i, e) in (0..).zip(fields) {
                path.push(i);
                self.hold(e, path);
                path.pop();
            }
            return;
        }
        match Target::of(e) {
            Target::Unknown => {}
            of => self.holds.push((path.clone(), of)),
        }
    }

    /// Of definition `d`; `None` where it has no code that may write.
    fn of((hir, o): (Whole<'_>, Overview<'_>), d: hir::DefId) -> Option<Own> {
        let captures: Vec<hir::LocalId> = match hir.def(d) {
            hir::Def::Fn(f) => f.captures.iter().map(|c| c.inner).collect(),
            _ => vec![],
        };
        let slots = hir.module_state().is_some();
        let mut found = false;
        let mut own = Own::default();
        walk_writes_of((hir, o), d, &mut |e| {
            found = true;
            if let hir::ExprKind::Assign { place, .. }
            | hir::ExprKind::CompoundAssign { place, .. } = &e.kind
            {
                if let (hir::ExprKind::Global(g), true) = (&place.kind, slots) {
                    own.assigned.push(*g);
                }
            }
            match own.writes.direct(hir, e, &captures, &mut own.calls) {
                Apart::No => {}
                Apart::Set => own.any_place = true,
                Apart::Calls(f) => {
                    own.any_place = true;
                    own.targets.push(Target::of(f));
                }
            }
        });
        own.calls.sort_unstable_by_key(|d| d.0);
        own.calls.dedup();
        if let hir::Def::Global(g) = hir.def(d) {
            own.hold(&g.init, &mut vec![]);
        }
        (found || !own.holds.is_empty()).then_some(own)
    }
}

/// [`FnWrites`] of the program. `keep`: with what each function says, for [`FnWrites::read_again`].
pub(super) fn fn_writes(hir: Whole<'_>, o: Overview<'_>, keep: bool) -> FnWrites {
    let defs = (0..hir.all_defs(o).len() as u32).map(hir::DefId);
    let own = defs
        .filter_map(|d| Some((d, Own::of((hir, o), d)?)))
        .collect();
    let mut all = FnWrites::sum((hir, o), &own, None);
    if keep {
        all.own = own;
    }
    all
}

impl FnWrites {
    /// The program's answers from what each definition says; `given`: [`Fixed::given`], where known.
    fn sum(
        (hir, o): (Whole<'_>, Overview<'_>),
        own: &FxHashMap<hir::DefId, Own>,
        given: Option<Uses>,
    ) -> FnWrites {
        let fixed = Fixed {
            assigned: own.values().flat_map(|o| &o.assigned).copied().collect(),
            given: given.map_or_else(OnceCell::new, OnceCell::from),
        };
        let mut variables = vec![];
        let mut places = vec![];
        for (&d, own) in own {
            let mut w = own.writes.clone();
            let mut calls = Cow::Borrowed(&own.calls[..]);
            for t in &own.targets {
                match fixed.runs(hir, t.clone()) {
                    Some(d) => calls.to_mut().push(d),
                    None => w.all = true,
                }
            }
            variables.push((d, w, calls));
            let mut w = own.writes.clone();
            w.all |= own.any_place;
            places.push((d, w, Cow::Borrowed(&own.calls[..])));
        }
        FnWrites {
            places: summary((hir, o), places, false),
            variables: summary((hir, o), variables, true),
            fixed,
            own: FxHashMap::default(),
        }
    }

    /// Of the program at hand, in which only the definitions `again` may say something else than in `old`, the
    /// one before (without it, only values of literals are others): what the answers were, unless they
    /// are the same.
    pub(super) fn read_again(
        &mut self,
        old: Option<Whole<'_>>,
        (hir, o): (Whole<'_>, Overview<'_>),
        again: &[hir::DefId],
    ) -> Option<FnWrites> {
        let mut same = true;
        if old.is_none() && !again.is_empty() && self.fixed.given.take().is_some() {
            same = false;
        }
        for &d in again {
            let was = self.own.remove(&d);
            let now = Own::of((hir, o), d);
            same &= was == now;
            self.own.extend(now.map(|now| (d, now)));
        }
        // Every use of a variable says whether another name may write into what it holds.
        let given = (self.fixed.given.get())
            .zip(old)
            .and_then(|(was, old)| given_again(was, (old, hir, o), again));
        if let Some(now) = &given {
            same &= (self.fixed.given.get()).is_some_and(|was| same_paths(was, now, |_| false));
        }
        if same {
            if let Some(now) = given {
                self.fixed.given = OnceCell::from(now);
            }
            return None;
        }
        let given = given.or_else(|| self.fixed.given.get().cloned());
        let own = std::mem::take(&mut self.own);
        let now = FnWrites::sum((hir, o), &own, given);
        let was = std::mem::replace(self, now);
        self.own = own;
        Some(was)
    }

    /// They are what one walk over the whole program gives.
    #[cfg(debug_assertions)]
    pub(super) fn assert_read_again(&self, hir: Whole<'_>, o: Overview<'_>) {
        let all = fn_writes(hir, o, true);
        let same = all.own == self.own
            && all.places == self.places
            && all.variables == self.variables
            && all.fixed.assigned == self.fixed.assigned
            && (self.fixed.given.get()).is_none_or(|g| g == all.fixed.given(hir));
        assert!(same, "ICE: reread: what functions store");
    }
}

/// The program's answers from what each function stores itself and the functions it calls: what a
/// function stores is handed on to its callers, and by each of them where that is news.
fn summary(
    (hir, o): (Whole<'_>, Overview<'_>),
    own: Vec<(hir::DefId, Writes, Cow<'_, [hir::DefId]>)>,
    variables: bool,
) -> Summary {
    let at: FxHashMap<hir::DefId, usize> = (own.iter().enumerate())
        .map(|(i, (d, ..))| (*d, i))
        .collect();
    let mut callers: Vec<Vec<usize>> = vec![vec![]; own.len()];
    for (i, (_, w, calls)) in own.iter().enumerate() {
        if w.all {
            continue;
        }
        for c in calls.iter() {
            if let Some(&c) = at.get(c) {
                // A function's calls come together: this finds the repeated ones.
                if callers[c].last() != Some(&i) {
                    callers[c].push(i);
                }
            }
        }
    }
    let mut writes: Vec<Writes> = vec![];
    let mut ids = vec![];
    for (d, w, _) in own {
        ids.push(d);
        writes.push(w);
    }
    let stores = |w: &Writes| *w != Writes::default();
    // Those that may store anything first: a caller of one is done.
    let (all, some): (Vec<usize>, Vec<usize>) = (0..writes.len())
        .filter(|&i| stores(&writes[i]))
        .partition(|&i| writes[i].all);
    let mut todo: Vec<usize> = some.into_iter().chain(all).collect();
    while let Some(i) = todo.pop() {
        let w = std::mem::take(&mut writes[i]);
        for &c in &callers[i] {
            if c != i && writes[c].add(&w) {
                todo.push(c);
            }
        }
        writes[i] = w;
    }
    let fns: FxHashMap<hir::DefId, Writes> = ids.into_iter().zip(writes).collect();
    let (mut hooks, mut own_hooks) = (Writes::default(), Writes::default());
    for d in hir.all_defs(o) {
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
                if variables && std && a.inspect == Some(h) {
                    continue;
                }
                if let Some(w) = fns.get(&h) {
                    hooks.add(w);
                    if !std {
                        own_hooks.add(w);
                    }
                }
            }
        }
    }
    Summary {
        fns,
        hooks,
        own_hooks,
    }
}

/// The constructor `new` of class `d` runs, if it has one; `None` where the values of its fields, or a
/// class it extends, may run other code.
fn made_by(hir: Whole<'_>, d: hir::DefId) -> Option<Option<hir::DefId>> {
    let hir::Def::Adt(a) = hir.def(d) else {
        return None;
    };
    let mut values = (a.fields.iter().filter_map(|f| f.default.as_ref()))
        .chain(a.inherited_inits.iter().map(|i| &i.init));
    if values.any(velt_sema::effects::may_change_memory) {
        return None;
    }
    match a.ctor {
        None if a.base.is_some() => None,
        ctor => Some(ctor),
    }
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

    /// May evaluating `e` write a member `name` of an object: does it, or a function it calls by name,
    /// store in one or run code not known here? `new C()` runs its constructor. What a hook of std's
    /// own types stores (std's inspect methods) is no member of the program's.
    pub(super) fn may_write_member(&mut self, e: &hir::Expr, name: &str) -> bool {
        if self.reads_may_run_code() {
            return true;
        }
        let hir = self.cx.hir;
        let (mut w, mut calls) = (Writes::default(), vec![]);
        let mut called = vec![];
        walk_expr_writes(e, &mut |x| match &x.kind {
            hir::ExprKind::New { def, .. } => match made_by(hir, *def) {
                Some(ctor) => calls.extend(ctor),
                None => w.all = true,
            },
            _ => {
                if let Apart::Calls(f) = w.direct(hir, x, &[], &mut calls) {
                    called.push(match f.kind {
                        hir::ExprKind::Local(l, _) => self.const_closures.get(&l).copied(),
                        _ => None,
                    });
                }
            }
        });
        for c in called {
            match c {
                Some(c) => calls.push(c),
                None => return true,
            }
        }
        for c in calls {
            if let Some(cw) = self.cx.fn_writes_of(c, false) {
                w.add(&cw);
            }
        }
        w.add(&self.cx.own_hook_writes());
        let named = |&(d, i): &(hir::DefId, u32)| {
            let fields = &self.cx.adt_def(d).fields;
            fields.get(i as usize).is_none_or(|f| f.name == name)
        };
        // A static field of a class is a variable of the module (`C.m`).
        let is_static = |d: &hir::DefId| match hir.def(*d) {
            hir::Def::Global(g) => g.name.rsplit_once('.').is_some_and(|(_, f)| f == name),
            _ => true,
        };
        w.all || w.any_field || w.fields.iter().any(named) || w.globals.iter().any(is_static)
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
        let keep = self.cx.glue_slots.keep_all;
        let table = self
            .cx
            .fn_writes
            .get_or_insert_with(|| record::table(|o| fn_writes(hir, o, keep)));
        let mut calls = vec![];
        walk_expr_writes(e, &mut |x| match w.direct(hir, x, &[], &mut calls) {
            Apart::No => {}
            Apart::Set => w.all |= !variables,
            Apart::Calls(_) if !variables => w.all = true,
            Apart::Calls(f) => {
                let known = match f.kind {
                    hir::ExprKind::Local(l, _) => self.const_closures.get(&l).copied(),
                    _ => {
                        let known = table.fixed.called(hir, f);
                        record::asked("called_fn", || f.span.say(), || known.say());
                        known
                    }
                };
                match known {
                    Some(d) => calls.push(d),
                    None => w.all = true,
                }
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
        self.note_reader(super::kept::About::Writes(d, variables));
        super::record::answer(what, d, |_| {
            self.writes_table(variables).fns.get(&d).cloned()
        })
    }

    /// [`Self::fn_writes_of`] the hooks std's runtime calls.
    pub(super) fn hook_writes(&mut self, variables: bool) -> Writes {
        let what = match variables {
            false => "hook_writes",
            true => "variable_hook_writes",
        };
        super::record::answer(what, (), |_| self.writes_table(variables).hooks.clone())
    }

    /// [`Self::hook_writes`] of the program's own types.
    pub(super) fn own_hook_writes(&mut self) -> Writes {
        super::record::answer("own_hook_writes", (), |_| {
            self.writes_table(false).own_hooks.clone()
        })
    }

    fn writes_table(&mut self, variables: bool) -> &Summary {
        let hir = self.hir;
        let keep = self.glue_slots.keep_all;
        let table = self
            .fn_writes
            .get_or_insert_with(|| record::table(|o| fn_writes(hir, o, keep)));
        match variables {
            false => &table.places,
            true => &table.variables,
        }
    }
}
