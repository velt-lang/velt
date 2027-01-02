//! What lowering asks: does this instance throw, does a value of this type?

use std::rc::Rc;

use velt_common::Span;
use velt_sema::hir::{Def, DefId, TyId, TyKind};

use super::solve::Node;
use super::{generated, Calm, CanThrow};
use crate::lower::glue::SlotKey;
use crate::lower::record::{self, Overview};
use crate::lower::{ice, Cx, FnLower, ThunkKind, Work};
use crate::vir::FuncId;

/// `VELT_CAN_THROW=why`: each instance's answer, as it is asked.
pub(in crate::lower) fn explains() -> bool {
    static WHY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WHY.get_or_init(|| std::env::var_os("VELT_CAN_THROW").is_some_and(|v| v == "why"))
}

/// `VELT_CAN_THROW=strict`: a function that throws where the answer was that it doesn't ends the
/// compiler (the goldens run so), instead of a pass more.
pub(in crate::lower) fn strict() -> bool {
    static STRICT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STRICT.get_or_init(|| std::env::var_os("VELT_CAN_THROW").is_some_and(|v| v == "strict"))
}

impl Cx<'_> {
    /// An error leaves the function being lowered, which was found to throw nothing.
    pub(in crate::lower) fn miss(&mut self) {
        let Some(d) = self.cur_def else {
            ice("an error leaves code of no function, which can_throw did not find")
        };
        let name = &self.fn_def(d).name;
        if strict() || self.counted_missed.contains(&d) {
            ice(format_args!(
                "`{name}` throws, which can_throw did not find"
            ));
        }
        if explains() {
            eprintln!("can_throw: missed that {name} throws");
        }
        self.missed.insert(d);
    }

    /// [`Self::miss`] of an error only this instance of a generic function has, by the type it is
    /// lowered for: none can_throw/ could have found.
    pub(in crate::lower) fn miss_instance(&mut self) {
        self.missed.extend(self.cur_def);
    }

    /// Counts what the pass that ends missed, for the next one: were there any?
    pub(in crate::lower) fn count_missed(&mut self) -> bool {
        if self.missed.is_empty() {
            return false;
        }
        self.counted_missed.append(&mut self.missed);
        self.can_throw = None;
        self.calm = None;
        #[cfg(test)]
        super::missing::missed();
        true
    }

    /// In a debug compiler, and a [`strict`] one: what the pass before found of what can throw is what this one would find.
    /// It goes by the checked program and the functions whose errors a pass missed, which are handed
    /// on with it.
    pub(in crate::lower) fn check_can_throw(&mut self) {
        let Some(had) = self
            .can_throw
            .clone()
            .filter(|_| cfg!(debug_assertions) || strict())
        else {
            return;
        };
        if let Some(d) = self.difference(crate::lower::record::between(), &had) {
            ice(format_args!("what can throw is another in this pass: {d}"));
        }
    }

    pub(in crate::lower) fn can_throw(&mut self, o: Overview<'_>) -> Rc<CanThrow> {
        if let Some(c) = &self.can_throw {
            if c.shapes != self.shapes.wanted {
                ice("what can throw was asked before it was known whether shapes are shared");
            }
            return c.clone();
        }
        #[cfg(test)]
        super::missing::solved();
        self.throws_solved += 1;
        let start = std::time::Instant::now();
        let p = self.hir.program(o);
        let profiled = std::env::var_os("VELT_LOWER_PROFILE").is_some();
        if let (true, Some(d)) = (profiled, self.solved_for) {
            let loud = self.calm.iter().flatten().find_map(|c| c.loud);
            let by = match loud.map(|d| p.def(d)) {
                Some(Def::Fn(f)) => &f.name,
                Some(Def::Adt(a)) => &a.name,
                Some(Def::Global(g)) => &g.name,
                _ => "",
            };
            let name = &self.fn_def(d).name;
            eprintln!("velt-lower: what can throw is solved for `{name}`: `{by}`");
        }
        let calm = self.with_calm(o, |c| c.all(p)).unwrap_or_default();
        let checked = cfg!(debug_assertions) || strict();
        let some = !calm.is_empty();
        let c = Rc::new(self.solve(o, calm));
        // (After it: what the whole is found by, `known_calls`, stays.)
        // (Solved a second time only where the checks are on.)
        if let Some(d) = (checked && some).then(|| self.difference(o, &c)).flatten() {
            ice(format_args!(
                "what can throw is another without the functions that throw nothing (calm.rs): {d}"
            ));
        }
        let hir = self.hir;
        if profiled {
            eprintln!("velt-lower: what can throw: {:?}, {c}", start.elapsed());
        }
        if checked {
            let known = self.all_known_calls(&[]);
            let knows = |e: &_| known.closure(hir, e);
            if let Some((d, at)) = velt_sema::closure_uses::used_otherwise(p, &c.by_name, &knows) {
                let name = &self.fn_def(d).name;
                ice(format_args!(
                    "`{name}` is a value at {at:?}, or called as one, and has the form of none"
                ));
            }
        }
        self.can_throw = Some(c.clone());
        // (It is asked no more.)
        self.calm = None;
        c
    }

    /// What the whole solve finds that `c`, found without the functions that are calm, hasn't, by name.
    fn difference(&mut self, o: Overview<'_>, c: &CanThrow) -> Option<String> {
        let d = self.solve(o, vec![]).difference(c)?;
        let mut out = String::new();
        let mut rest = d.as_str();
        while let Some(at) = rest.find("DefId(") {
            let (before, from) = rest.split_at(at + "DefId(".len());
            let end = from.find(')').unwrap_or(from.len());
            out.push_str(before);
            let n: Option<u32> = from[..end].parse().ok();
            let def = n.map(|n| self.hir.program(o).def(DefId(n)));
            match def {
                Some(Def::Fn(f)) => out.push_str(&f.name),
                Some(Def::Adt(a)) => out.push_str(&a.name),
                _ => out.push_str(&from[..end]),
            }
            rest = &from[end..];
        }
        out.push_str(rest);
        Some(out)
    }

    /// What can throw, but for the definitions that are `calm`.
    fn solve(&mut self, o: Overview<'_>, calm: Vec<bool>) -> CanThrow {
        let known = self.all_known_calls(&calm);
        let hir = self.hir;
        CanThrow::of(
            hir.program(o),
            &mut self.types,
            &self.counted_missed,
            self.standing.clone(),
            self.shapes.wanted,
            Some(super::Closures { known: &known, hir }),
            calm,
        )
    }

    /// `f` of the functions that throw nothing whatever else the program has (calm.rs), where there are
    /// any: not where a read of an array or a record may be one of a view, which may throw.
    pub(super) fn with_calm<T>(
        &mut self,
        o: Overview<'_>,
        f: impl FnOnce(&mut Calm) -> T,
    ) -> Option<T> {
        if !(self.standing.arrays.is_empty() && self.standing.records.is_empty()) {
            return None;
        }
        let p = self.hir.program(o);
        let missed = &self.counted_missed;
        let calm = (self.calm).get_or_insert_with(|| Calm::new(p, missed).map(Box::new));
        calm.as_mut().map(|c| f(c))
    }

    /// Is `n` known to throw nothing without the whole program having been solved? No more is looked for
    /// once it was. A compiler with its checks on asks what was solved too.
    fn calm(&mut self, o: Overview<'_>, n: Node) -> bool {
        if self.can_throw.is_some() || explains() {
            return false;
        }
        let p = self.hir.program(o);
        let quiet = self.with_calm(o, |c| {
            let quiet = c.quiet(p, n);
            if quiet {
                c.said.insert(n);
            }
            quiet
        });
        let quiet = quiet == Some(true);
        if quiet && (cfg!(debug_assertions) || strict()) {
            if self.calm_checked.is_none() {
                self.calm_checked = Some(Rc::new(self.solve(o, vec![])));
            }
            if self.calm_checked.as_ref().is_some_and(|c| c.otherwise(n)) {
                ice(format_args!(
                    "{n:?} may throw, which calm.rs says it doesn't"
                ));
            }
        }
        quiet
    }

    /// [`Self::calm`] of the function `d`, which is no closure: what one throws goes by its type.
    fn calm_fn(&mut self, o: Overview<'_>, d: DefId) -> bool {
        // (Asked of every call: once the program is solved, no name is looked through.)
        if self.can_throw.is_some() {
            return false;
        }
        let f = self.fn_def(d);
        let calm = f.captures.is_empty() && !f.name.contains('{') && self.calm(o, Node::Fn(d));
        self.solved_for = (!calm).then_some(d);
        calm
    }

    /// Have all functions compiled so far for ones that throw nothing (`calm`, before an edit) stayed so?
    /// Where one may throw now, or there is no such answer any more, what is solved of the edited program
    /// says it. `None`: they have; else what is another.
    pub(in crate::lower) fn calm_still(&mut self, o: Overview<'_>) -> Option<String> {
        let had = std::mem::take(&mut self.calm);
        self.calm_checked = None;
        let p = self.hir.program(o);
        // (Nobody calls one that is gone.)
        let there = |n: &Node| !matches!(n, Node::Fn(d) if d.0 as usize >= p.defs.len());
        let said = had.flatten().map(|c| c.said.into_iter().filter(there))?;
        let said: Vec<Node> = said.collect();
        let still = self.with_calm(o, |c| {
            let still = said.iter().all(|&n| c.quiet(p, n));
            c.said.extend(said.iter().copied());
            still
        });
        if still == Some(true) {
            return None;
        }
        let now = self.can_throw(o);
        if now.views || now.traps {
            return Some("accessors".into());
        }
        let n = said.into_iter().find(|&n| now.otherwise(n))?;
        Some(match n {
            Node::Fn(d) => format!("`{}` throws something now", self.fn_def(d).name),
            _ => "a method in a table throws something now".into(),
        })
    }

    /// Does a value of the function type `t`, or a step of a generator of the type `t`, whose
    /// type says it may, throw?
    pub(in crate::lower) fn value_throws(&mut self, t: TyId) -> bool {
        record::answer("value_throws", t, |o| {
            let c = self.can_throw(o);
            let known = c.values.borrow().get(&t).copied();
            let yes = c.value(self.hir.program(o), &mut self.types, t);
            if explains() {
                let of = c.explain(self.hir.program(o), &mut self.types, t);
                eprintln!(
                    "can_throw: {t:?} {:?}: {yes} (solved: {known:?}): {of}",
                    self.types.kind(t)
                );
            }
            yes
        })
    }

    /// Does the instance `d<targs>`, whose type says it may, throw?
    pub(in crate::lower) fn instance_throws(&mut self, d: DefId, targs: &[TyId]) -> bool {
        // Whoever asks says so (record.rs), also of what is found already.
        record::answer("instance_throws", (d, targs), |o| {
            if let Some(&yes) = self.instances_throw.get(&(d, targs.to_vec())) {
                return yes;
            }
            let yes = !self.calm_fn(o, d) && self.find_instance_throws(o, d, targs);
            self.explain_instance(o, d, targs, yes);
            self.instances_throw.insert((d, targs.to_vec()), yes);
            yes
        })
    }

    /// Prints the answer of an instance for `VELT_CAN_THROW=why`.
    fn explain_instance(&mut self, o: Overview<'_>, d: DefId, targs: &[TyId], yes: bool) {
        if explains() {
            let c = self.can_throw(o);
            let by: Vec<_> = c.by.get(&d).into_iter().flatten().copied().collect();
            let types = |ts: &[TyId]| {
                ts.iter()
                    // (Of a body that types share, one may be a placeholder.)
                    .map(|t| format!("{:?}", self.types.kind(*t)))
                    .collect::<Vec<_>>()
            };
            eprintln!(
                "can_throw: {} {:?}: {yes} (whatever: {}, by {:?}, closure {})",
                self.fn_def(d).name,
                types(targs),
                c.throws(d),
                types(&by),
                c.closures.contains_key(&d),
            );
        }
    }

    /// May a step of the generator function `d` throw, for `targs`, or its close?
    pub(in crate::lower) fn steps_throw(&mut self, d: DefId, targs: &[TyId]) -> bool {
        record::answer("steps_throw", (d, targs), |o| {
            let c = self.can_throw(o);
            // (One that throws nothing, whatever it is for, isn't among those made.)
            let Some(m) = c.made.iter().find(|m| m.generator && m.of == d) else {
                return c.bodies.contains(&d);
            };
            m.throws || m.by.iter().any(|&t| self.made_type_throws(t, targs))
        })
    }

    /// May the body of the async function `d` throw, or the steps of the generator function `d`? Its promise's type says so of every one's in
    /// a program with one error type for all (promise_payloads.rs), and its layout goes by that.
    pub(in crate::lower) fn body_throws(&mut self, d: DefId) -> bool {
        record::answer("body_throws", d, |o| self.can_throw(o).bodies.contains(&d))
    }

    /// May a promise of a `t` reject, in a program with one error type for all (promises.rs)?
    pub(in crate::lower) fn promise_rejects(&mut self, t: TyId) -> bool {
        record::answer("promise_rejects", t, |o| {
            (self.can_throw(o)).promise(self.hir.program(o), &self.types, t)
        })
    }

    /// Do the slots of an `any` carry the error of a function they call back to who asked
    /// (`Program::any_calls_throw`)? With one error type for all also that of an accessor, and
    /// velt_sema says yes of every program: whether an `any` of this one can hold such a function is
    /// known here. A program without one has no report of an uncaught `any`, which prints whatever an
    /// `any` holds.
    pub(in crate::lower) fn any_calls_throw(&mut self) -> bool {
        match self.hir.types().one_error {
            Some(_) => self.held_throws(),
            None => self.hir.any_calls_throw(),
        }
    }

    /// May a function throw that an `any` can hold, or a member of what one holds?
    pub(in crate::lower) fn held_throws(&mut self) -> bool {
        record::answer("held_throws", (), |o| self.can_throw(o).held)
    }

    /// May a proxy's trap that throws run while an `any` is converted, in a program with one error
    /// type for all (which then has std's `anyThrownError`)?
    pub(in crate::lower) fn conversions_run_code(&mut self) -> bool {
        self.hir.types().one_error.is_some()
            && (self.trap_errors() || self.held_throws())
            && (self.std_hook_if_loaded(velt_common::std_hook!(any_thrown_error))).is_some()
    }

    /// Is `d` one of the functions called as ones that throw nothing, by their address or their
    /// symbol, though it may, in a program with one error type for all? What such a one throws is
    /// uncaught.
    pub(in crate::lower) fn plain_fn(&mut self, d: DefId) -> bool {
        if self.hir.types().one_error.is_none() {
            return false;
        }
        self.hir.entry_of(d).is_some()
            || record::answer("plain_fn", d, |o| {
                !self.calm_fn(o, d) && self.can_throw(o).plain.contains(&d)
            })
    }

    /// May a proxy run code of the program? With one error type for all std's methods of a proxy may
    /// throw what any handler's traps do, of which a program without one has none.
    pub(in crate::lower) fn proxy_traps(&mut self) -> bool {
        self.hir.types().one_error.is_none()
            || record::answer("proxy_traps", (), |o| self.can_throw(o).trapped)
    }

    /// May an `any` hold a proxy, and may its trap throw what a caller's `catch` takes?
    pub(in crate::lower) fn any_proxies(&mut self) -> (bool, bool) {
        if self.hir.types().one_error.is_none() {
            return (true, true);
        }
        record::answer("any_proxies", (), |o| {
            let c = self.can_throw(o);
            (c.proxy_in_any, c.trap_in_any)
        })
    }

    /// Does velt_sema count what a trap throws (`Program::proxy_field_errors`), or may an accessor
    /// read through a view of its object throw? With one error type for all, whether a trap may.
    pub(in crate::lower) fn trap_errors(&mut self) -> bool {
        let one = self.hir.types().one_error.is_some();
        self.hir.proxy_field_errors() || one && self.views_throw()
    }

    /// May an accessor read through a view of its object throw, or a trap of a proxy?
    pub(in crate::lower) fn views_throw(&mut self) -> bool {
        record::answer("views_throw", (), |o| {
            // (There are neither proxies nor views.)
            if self.can_throw.is_none() && self.with_calm(o, |_| ()).is_some() {
                return false;
            }
            let c = self.can_throw(o);
            c.views || c.traps
        })
    }

    /// The function type of closure `d`, in its own terms.
    pub(in crate::lower) fn closure_type(&mut self, d: DefId) -> Option<TyId> {
        record::answer("closure_type", d, |o| {
            self.can_throw(o).closures.get(&d).copied()
        })
    }

    /// Did velt_sema count the operation at `at` as one that throws by itself?
    pub(in crate::lower) fn counted_throwing(&mut self, at: Span) -> bool {
        record::answer("counted_throwing", at, |o| {
            self.hir.program(o).throwing_ops.contains(&at)
        })
    }

    /// Has the generator function `d` a `finally` that may throw ([`scan::finally_may_throw`])?
    pub(in crate::lower) fn finally_may_throw(&mut self, d: DefId) -> bool {
        record::answer("finally_may_throw", d, |o| {
            super::finally_may_throw(self.hir.program(o), &self.fn_def(d).body.block)
        })
    }

    /// What a call of the closure that `f` is known to hold gives, for `targs`: whether it may be an
    /// error, and whether as that of a function is, not by its type. `None`: any function of the type.
    pub(in crate::lower) fn known_throws(
        &mut self,
        f: &velt_sema::hir::Expr,
        targs: &[TyId],
    ) -> Option<(bool, bool)> {
        self.hir.types().one_error?;
        let Some(crate::lower::known_calls::Held::Closure(d)) = self.held_fn(f) else {
            return None;
        };
        let c = self.fn_def(d);
        let known = !c.is_async && !c.is_generator;
        known.then(|| (self.closure_throws(d, targs), self.only_called(d)))
    }

    /// A call of `f` goes by its type. A compiler with its checks on stops where `f` is a variable that
    /// holds one closure: its code may have another form (a copy of the call that isn't known).
    pub(in crate::lower) fn check_unknown(&mut self, f: &velt_sema::hir::Expr) {
        if !(cfg!(debug_assertions) || strict()) || self.hir.types().one_error.is_none() {
            return;
        }
        let (velt_sema::hir::ExprKind::Local(l, _), Some(d)) = (&f.kind, self.cur_def) else {
            return;
        };
        if self.held_for_good(d, *l) && self.held_fn(f).is_none() {
            ice(format_args!(
                "the call at {:?} doesn't know which closure it is of",
                f.span
            ));
        }
    }

    /// Is the closure `d` only ever called, by its constant's name (`CanThrow::by_name`)?
    pub(in crate::lower) fn only_called(&mut self, d: DefId) -> bool {
        record::answer("only_called", d, |o| self.can_throw(o).by_name.contains(&d))
    }

    /// Does the code of the closure `d` throw, whatever another value of its type does?
    pub(in crate::lower) fn closure_throws(&mut self, d: DefId, targs: &[TyId]) -> bool {
        record::answer("closure_throws", (d, targs), |o| {
            let c = self.can_throw(o);
            let by = c.by.get(&d).into_iter().flatten();
            c.throws(d) || by.into_iter().any(|&t| self.made_type_throws(t, targs))
        })
    }

    /// The closure only called by its name, if any, whose code is made for another answer than its callers go by:
    /// it would give its result by a pointer they don't hand it, or the other way round. None is, where a reload
    /// (kept.rs) asks again what it has to.
    pub(in crate::lower) fn made_otherwise(&mut self) -> Option<&str> {
        let known = self.can_throw.clone()?;
        let made: Vec<(DefId, Vec<TyId>, bool)> = (self.instances_throw.iter())
            .filter(|((d, _), _)| known.by_name.contains(d))
            .map(|((d, targs), yes)| (*d, targs.clone(), *yes))
            .collect();
        let other = |(d, targs, yes): &(_, Vec<_>, _)| self.closure_throws(*d, targs) != *yes;
        let (d, ..) = made.into_iter().find(other)?;
        Some(&self.fn_def(d).name)
    }

    /// Is `d` a closure whose type says that it may throw, which it doesn't?
    pub(in crate::lower) fn quiet_closure(&mut self, d: DefId, targs: &[TyId]) -> bool {
        self.closure_type(d).is_some() && !self.closure_throws(d, targs)
    }

    fn find_instance_throws(&mut self, o: Overview<'_>, d: DefId, targs: &[TyId]) -> bool {
        let c = self.can_throw(o);
        if let Some(&t) = c.closures.get(&d) {
            return self.made_type_throws(t, targs);
        }
        if let Some(yes) = self.generated_throws(d, targs) {
            return yes;
        }
        let by = c.by.get(&d).into_iter().flatten();
        c.throws(d) || by.into_iter().any(|&t| self.made_type_throws(t, targs))
    }

    /// Does a value of the type `t` for `targs` throw? Its canonical type says (types.rs).
    fn made_type_throws(&mut self, t: TyId, targs: &[TyId]) -> bool {
        // The type is asked about, not used here. What can't be reduced is no error then: an `any` of
        // a class asks about all its methods, also one that nothing calls, whose types velt_sema
        // wasn't asked for (`(keyof T) & string` at `void`).
        self.asking(|cx| cx.find_made_type_throws(t, targs))
    }

    fn find_made_type_throws(&mut self, t: TyId, targs: &[TyId]) -> bool {
        // What may hold both nothings is for the function to say whose code uses it, also where one
        // it calls does (`(V | null)[]` of a record's order).
        let clashes = self.nothing_clashes.len();
        if let Some((d, of)) = generated::instance(|d| self.hir.def(d), &self.types, t) {
            let of: Vec<TyId> = of.to_vec().iter().map(|&t| self.subst(t, targs)).collect();
            self.nothing_clashes.truncate(clashes);
            return self.instance_throws(d, &of);
        }
        let t = self.subst(t, targs);
        self.nothing_clashes.truncate(clashes);
        match self.kind(t) {
            TyKind::FnPtr { throws, .. } => self.error_ty(Some(throws)).is_some(),
            // What an operation on a record does (record_views.rs).
            TyKind::Shared(r) => self.any_view_of(r) && (self.value_throws(t) || self.lost_view(r)),
            TyKind::Adt(..) if self.is_record(t) => {
                self.any_view_of(t) && (self.value_throws(t) || self.lost_view(t))
            }
            TyKind::Adt(_, args) if args.len() > 1 => {
                self.error_ty(Some(args[1])).is_some() && self.value_throws(t)
            }
            TyKind::Array(_) => self.value_throws(t) || self.lost_view(t),
            TyKind::Ptr(_) => self.value_throws(t),
            _ => true,
        }
    }

    /// May an array or a record of the type `t` be a view by lowering's own set, and not by the one that what throws
    /// was found by? The two are one (standing.rs), so this is a mistake there, and a silent one: no
    /// operation of velt_sema's says that such a read may throw, and its error would end the program as
    /// uncaught. Counted as throwing, whoever calls for it misses it aloud.
    fn lost_view(&mut self, t: TyId) -> bool {
        let viewed = self.array_view(t) || self.record_view(t);
        let lost = viewed
            && record::answer("lost_view", t, |o| {
                let p = self.hir.program(o);
                (self.can_throw(o)).lost_view(p, &self.types, t)
            });
        if lost && strict() {
            ice(format_args!(
                "{:?} may be a view, which can_throw did not find",
                self.kind(t)
            ));
        }
        lost
    }

    /// Does slot `slot` of the interface `iface`, whose type says it may, throw? Of a class: with
    /// one error type for all, does a method in the slot (of the class that has it first)?
    pub(in crate::lower) fn slot_can_throw(&mut self, iface: DefId, slot: u32) -> bool {
        record::answer("slot_can_throw", (iface, slot), |o| {
            !self.calm(o, Node::Slot(iface, slot))
                && self.can_throw(o).slots.contains(&(iface, slot))
        })
    }

    /// The code of `d<targs>` goes where callers know only the type `place`, by which it throws
    /// as `says`. They must agree: a caller that expects a plain result has no place for an error,
    /// and the function would write over its frame. A wrong answer stops the compiler here, in
    /// every build.
    pub(in crate::lower) fn meets(
        &mut self,
        d: DefId,
        targs: &[TyId],
        says: Option<TyId>,
        place: &str,
    ) {
        let own = self.call_sig(d, targs).1;
        if own.is_some() != says.is_some() {
            let (yes, no) = match own {
                Some(_) => ("throws", "one that doesn't"),
                None => ("doesn't throw", "one that does"),
            };
            ice(format_args!(
                "`{}` {yes}, and {place} takes it for {no} (can_throw)",
                self.fn_def(d).name
            ));
        }
    }

    /// [`meets`](Self::meets) of the methods of class `cls`'s table and those they override, whose
    /// callers ask the method of the class they know.
    pub(in crate::lower) fn overrides_meet(&mut self, cls: TyId) {
        let TyKind::Adt(d, _) = self.kind(cls) else {
            return;
        };
        let Some(base) = self.bases_of(cls).first().copied() else {
            return;
        };
        let TyKind::Adt(b, _) = self.kind(base) else {
            return;
        };
        let (own, over) = (&self.adt_def(d).vtable, &self.adt_def(b).vtable);
        for (slot, (&m, &o)) in own.iter().zip(over).enumerate() {
            // (An async function or a generator gets an entry that says what the slot does.)
            if m == o || self.hir.types().one_error.is_some() && self.quiet_call(m) {
                continue;
            }
            let targs = self.method_targs(o, base);
            let says = self.class_slot_throws((b, slot as u32), (o, &targs));
            let targs = self.method_targs(m, cls);
            self.meets(m, &targs, says, "a class's table");
        }
    }

    /// [`meets`](Self::meets) of method `m`, in slot `slot` of the table of implementation `index`
    /// for `ty`.
    pub(in crate::lower) fn slot_meets(
        &mut self,
        index: u32,
        slot: u32,
        m: (DefId, &[TyId]),
        ty: TyId,
    ) {
        let iargs = self.impl_iface_args(index, ty);
        let iface = self.hir.imp(index).iface;
        self.entry_meets(&(iface, iargs, slot), m);
    }

    /// solve.rs `quiet_call` and `slot_class`, asked while code is made.
    fn quiet_call(&self, d: DefId) -> bool {
        let f = self.fn_def(d);
        f.is_generator || f.is_async
    }

    fn slot_class(&mut self, d: DefId, slot: u32) -> DefId {
        let mut at = d;
        while let Some(base) = self.adt_def(at).base {
            let TyKind::Adt(b, _) = self.kind(base) else {
                break;
            };
            if slot as usize >= self.adt_def(b).vtable.len() {
                break;
            }
            at = b;
        }
        at
    }

    /// What a call of `m<targs>` through slot `slot` of the class `d`'s table throws.
    pub(in crate::lower) fn class_slot_throws(
        &mut self,
        (d, slot): (DefId, u32),
        (m, targs): (DefId, &[TyId]),
    ) -> Option<TyId> {
        let one = self.hir.types().one_error;
        if one.is_none() || !self.quiet_call(m) {
            return self.call_sig(m, targs).1;
        }
        let class = self.slot_class(d, slot);
        one.filter(|_| self.slot_can_throw(class, slot))
    }

    /// The entry of slot `slot` of the class `d`'s table for the method `m<targs>`.
    pub(in crate::lower) fn class_slot_entry(
        &mut self,
        (d, slot): (DefId, u32),
        (m, targs): (DefId, Vec<TyId>),
    ) -> FuncId {
        if self.hir.types().one_error.is_some() && self.quiet_call(m) {
            if let Some(e) = self.class_slot_throws((d, slot), (m, &targs)) {
                return self.func(Work::Thunk(ThunkKind::SelfThrows(e), m, targs));
            }
        }
        self.self_entry(m, targs)
    }

    /// What slot `slot` of implementation `index` for `ty` throws where its method `m` is a
    /// generator or async, whose call throws nothing (solve.rs leaves it out of the slot's answer).
    pub(in crate::lower) fn slot_adds_errors(
        &mut self,
        index: u32,
        slot: u32,
        m: DefId,
        ty: TyId,
    ) -> Option<TyId> {
        let iargs = self.impl_iface_args(index, ty);
        let iface = self.hir.imp(index).iface;
        self.entry_adds_errors(&(iface, iargs, slot), m)
    }

    /// [`slot_adds_errors`](Self::slot_adds_errors) of the code `d` in slot `key` of a table.
    pub(in crate::lower) fn entry_adds_errors(&mut self, key: &SlotKey, d: DefId) -> Option<TyId> {
        let f = self.fn_def(d);
        if !f.is_generator && !(f.is_async && self.hir.types().one_error.is_some()) {
            return None;
        }
        self.slot_throws(key.0, key.2, &key.1)
    }

    /// [`meets`](Self::meets) of the code `d<targs>` in a table's slot.
    pub(in crate::lower) fn entry_meets(&mut self, key: &SlotKey, (d, targs): (DefId, &[TyId])) {
        let says = self.slot_throws(key.0, key.2, &key.1);
        self.meets(d, targs, says, "an interface's table");
    }
}

impl FnLower<'_, '_> {
    /// `d<targs>` called through a bound gives a function value where the call has one of type
    /// `ty`: both types must say the same of whether it throws (see [`Cx::meets`]).
    pub(in crate::lower) fn same_function_type(&mut self, d: DefId, targs: &[TyId], ty: TyId) {
        let (gives, has) = (self.cx.call_sig(d, targs).0, self.sub(ty));
        let throws = |cx: &mut Cx<'_>, t: TyId| match cx.kind(t) {
            TyKind::FnPtr { throws, .. } => Some(cx.error_ty(Some(throws)).is_some()),
            _ => None,
        };
        let (Some(gives), Some(has)) = (throws(self.cx, gives), throws(self.cx, has)) else {
            return;
        };
        if gives != has {
            ice(format_args!(
                "the function `{}` gives is taken for one that {} (can_throw)",
                self.cx.fn_def(d).name,
                if has { "throws" } else { "doesn't throw" }
            ));
        }
    }
}
