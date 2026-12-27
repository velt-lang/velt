//! `VELT_THROW_REACH=1`: how much of what "may throw" does so only for code that lowering built none
//! of (a count, for a throwaway branch). The answers are found a second time from the bodies of what
//! was built alone, and compared; nothing is lowered by them. The second answers are a little too
//! good: with fewer ways out less would have been built.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{Def, DefId, Program, TyId, TyKind};

use super::solve::{Node, Solver};
use super::types::alike;
use super::CanThrow;
use crate::lower::work_defs::work_def;
use crate::lower::{Cx, Work};
use crate::vir::FuncId;

/// By what a call may throw.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::lower) enum By {
    /// The function's own answer.
    Code(FuncId),
    /// The method's of a class's table, or for one whose call is quiet its slot's.
    Method((DefId, u32), DefId, Vec<TyId>),
    Slot(DefId, u32),
    Value(TyId),
    Await(TyId),
    Unknown,
}

/// What lowering met, where it is counted.
#[derive(Default)]
pub(in crate::lower) struct Reach(RefCell<Met>);

#[derive(Default)]
struct Met {
    defs: FxHashSet<DefId>,
    next: Vec<By>,
    awaited: Option<TyId>,
    /// The calls with a test and a way out.
    calls: Vec<By>,
}

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_THROW_REACH").is_some())
}

impl Reach {
    pub(in crate::lower) fn met(&self, d: DefId) {
        if on() {
            self.0.borrow_mut().defs.insert(d);
        }
    }

    pub(in crate::lower) fn by(&self, by: By) {
        if on() {
            self.0.borrow_mut().next.push(by);
        }
    }

    pub(in crate::lower) fn done(&self) {
        if on() {
            self.0.borrow_mut().next.pop();
        }
    }

    pub(in crate::lower) fn awaited(&self, value: TyId) {
        if on() {
            self.0.borrow_mut().calls.push(By::Await(value));
        }
    }

    pub(in crate::lower) fn call(&self, of: Option<FuncId>) {
        if on() {
            let mut met = self.0.borrow_mut();
            let by = match of {
                Some(f) => By::Code(f),
                None => met.next.last().cloned().unwrap_or(By::Unknown),
            };
            met.calls.push(by);
        }
    }
}

/// Why something throws: the last function nothing reached on the way, and what it throws through.
type Blame = (Option<DefId>, String, &'static str);

struct Causes<'a> {
    p: &'a Program,
    all: &'a CanThrow,
    reached: &'a FxHashSet<DefId>,
}

impl Causes<'_> {
    /// From `n` back to a function that nothing reached.
    fn of(&self, n: Node, kinds: &dyn Fn(TyId) -> String) -> Blame {
        let (mut at, mut through) = (n, n);
        for _ in 0..100_000 {
            if let Node::Fn(d) | Node::Body(d) | Node::Steps(d) = at {
                if !self.reached.contains(&d) {
                    let (what, reason) = self.named(through, kinds);
                    return (Some(d), what, reason);
                }
            }
            through = at;
            match self.all.why.get(&at) {
                Some(&before) => at = before,
                None => break,
            }
        }
        let (what, reason) = self.named(through, kinds);
        (None, what, reason)
    }

    /// Of a value of type `t`.
    fn of_value(
        &self,
        t: TyId,
        types: &mut velt_sema::hir::TyTable,
        kinds: &dyn Fn(TyId) -> String,
    ) -> Blame {
        for m in &self.all.made {
            if (m.throws || !m.by.is_empty())
                && !self.reached.contains(&m.of)
                && alike(self.p, types, m.ty, t, &mut vec![])
            {
                return (Some(m.of), kinds(t), "function type");
            }
        }
        for m in &self.all.made {
            if m.throws && alike(self.p, types, m.ty, t, &mut vec![]) {
                let n = match m.generator {
                    true => Node::Steps(m.of),
                    false => Node::Fn(m.of),
                };
                return self.of(n, kinds);
            }
        }
        (None, kinds(t), "function type")
    }

    fn named(&self, n: Node, kinds: &dyn Fn(TyId) -> String) -> (String, &'static str) {
        let name = |d: DefId| match self.p.def(d) {
            Def::Fn(f) => f.name.clone(),
            Def::Adt(a) => a.name.clone(),
            Def::Interface(i) => i.name.clone(),
            _ => "?".to_string(),
        };
        match n {
            Node::Value(t) => (kinds(t), "function type"),
            Node::Slot(d, s) => {
                let of = match self.p.def(d) {
                    Def::Interface(i) => i.methods.get(s as usize).map(|m| m.name.clone()),
                    Def::Adt(a) => a.vtable.get(s as usize).map(|&m| name(m)),
                    _ => None,
                };
                (format!("{}.{}", name(d), of.unwrap_or_default()), "slot")
            }
            Node::Getter => ("an operation on an any".into(), "getter"),
            Node::Held => ("what an any holds".into(), "getter"),
            Node::Text => ("an object's text".into(), "other"),
            Node::Fn(d) | Node::Body(d) | Node::Steps(d) | Node::Inits(d) => (name(d), "other"),
        }
    }
}

impl Cx<'_> {
    /// Prints the count.
    pub(in crate::lower) fn count_reach(&mut self) {
        if !on() || self.hir.types().one_error.is_none() {
            return;
        }
        let o = crate::lower::record::between();
        let all = self.can_throw(o);
        let met = std::mem::take(&mut *self.reach.0.borrow_mut());
        let mut reached = met.defs;
        reached.extend(self.work_map.keys().filter_map(work_def));
        let p = self.hir.program(o);
        let built = reached.len();
        // A closure that a built function has, and that no code was built of: called in place.
        let mut in_place = 0;
        for (i, def) in p.defs.iter().enumerate() {
            let d = DefId(i as u32);
            match def {
                // What an object's fields begin with, where the class is made.
                Def::Adt(a) if a.ctor.is_none_or(|c| reached.contains(&c)) => {
                    reached.insert(d);
                }
                Def::Fn(f) if f.name.contains("::{closure#") && !reached.contains(&d) => {
                    let of = f.name.rsplit_once("::{closure#").map(|x| x.0);
                    in_place += usize::from(reached.iter().any(|&r| {
                        matches!(p.def(r), Def::Fn(o) if Some(o.name.as_str()) == of)
                    }));
                }
                _ => {}
            }
        }
        let start = Instant::now();
        let mut again = Solver::new(p, &mut self.types, &self.standing);
        again.shapes = self.shapes.wanted;
        again.only = Some(reached.clone());
        let mut few = again.solve(&self.counted_missed);
        few.shapes = self.shapes.wanted;
        few.standing = self.standing.clone();
        let took = start.elapsed();
        let few = Rc::new(few);
        let missed = self.counted_missed.len();
        eprintln!("throw-reach: definitions {}, functions and constants met {built}, closures without code of their own in a built function {in_place}, missed {missed}, the second answer took {took:?}", p.defs.len());

        // Of the functions built, by instance.
        let mut works: Vec<(DefId, Vec<TyId>)> = vec![];
        let mut seen = FxHashSet::default();
        for w in self.work_map.keys() {
            let mut w = w.clone();
            while let Work::Checked(i) | Work::Read(i) | Work::ReadOwn(i) | Work::ByMode(i) | Work::Deferred(i) = w {
                w = *i;
            }
            if let Work::Fn(d, a) | Work::Apart(d, a) | Work::Poll(d, a) = w {
                if seen.insert((d, a.clone())) {
                    works.push((d, a));
                }
            }
        }
        works.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let of = |cx: &mut Self, c: &Rc<CanThrow>, (d, a): &(DefId, Vec<TyId>)| {
            let quiet = matches!(cx.hir.def(*d), Def::Fn(f) if f.is_async || f.is_generator);
            if quiet {
                return c.bodies.contains(d);
            }
            if c.plain.contains(d) {
                return false;
            }
            let had = cx.can_throw.replace(c.clone());
            let yes = cx.find_instance_throws(o, *d, a);
            cx.can_throw = had;
            yes
        };
        let (mut was, mut now, mut defs) = (0, 0, [FxHashSet::default(), FxHashSet::default()]);
        for w in &works {
            let (a, b) = (of(self, &all, w), of(self, &few, w));
            was += usize::from(a);
            now += usize::from(b);
            if a {
                defs[0].insert(w.0);
            }
            if b {
                defs[1].insert(w.0);
            }
            if b && !a {
                eprintln!("throw-reach: MORE: {}", self.fn_def(w.0).name);
            }
        }
        eprintln!("throw-reach: functions built {}, may throw {was}, by what is reached {now}, lost {}; by definition {} -> {}", works.len(), was - now, defs[0].len(), defs[1].len());

        // The types asked about.
        let asked: Vec<(TyId, bool)> = all.values.borrow().iter().map(|(t, y)| (*t, *y)).collect();
        let mut rows: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
        for (t, yes) in asked {
            let kind = match self.types.kind(t) {
                TyKind::FnPtr { .. } => "function types",
                TyKind::Array(_) => "array types",
                _ => "generator types",
            };
            let still = yes && few.value(p, &mut self.types, t);
            let r = rows.entry(kind).or_default();
            *r = (r.0 + 1, r.1 + usize::from(yes), r.2 + usize::from(still));
        }
        let mut promised: FxHashSet<TyId> = FxHashSet::default();
        for w in &works {
            if let Def::Fn(f) = self.hir.def(w.0) {
                if f.is_async && !f.is_generator {
                    let r = self.async_result(f);
                    promised.insert(self.subst(r, &w.1));
                }
            }
        }
        for t in promised {
            let yes = all.promise(p, &self.types, t);
            let still = yes && few.promise(p, &self.types, t);
            let r = rows.entry("promises of built async functions").or_default();
            *r = (r.0 + 1, r.1 + usize::from(yes), r.2 + usize::from(still));
        }
        for (kind, (n, yes, still)) in rows {
            eprintln!("throw-reach: {kind} asked {n}, may throw {yes}, by what is reached {still}, lost {}", yes - still);
        }
        let kept = all.slots.iter().filter(|s| few.slots.contains(s)).count();
        eprintln!("throw-reach: slots that may throw {}, by what is reached {kept}, lost {}", all.slots.len(), all.slots.len() - kept);
        eprintln!("throw-reach: program-wide held {}->{} texts {}->{} views {}->{} traps {}->{} trapped {}->{} runs_traps {}->{}", all.held, few.held, all.texts, few.texts, all.views, few.views, all.traps, few.traps, all.trapped, few.trapped, all.runs_traps, few.runs_traps);

        // The calls with a way out.
        let by_id: FxHashMap<FuncId, Work> =
            self.work_map.iter().map(|(w, f)| (*f, w.clone())).collect();
        let causes = Causes { p, all: &all, reached: &reached };
        let mut kinds: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
        let mut blamed: FxHashMap<(String, String, &str), usize> = FxHashMap::default();
        // (An await is said by itself, and then as the call whose result is tested.)
        let mut skip = false;
        let total = met.calls.len();
        let mut unknown = 0;
        for by in &met.calls {
            let _ = std::mem::take(&mut skip);
            let mut instance = |cx: &mut Self, d: DefId, a: &Vec<TyId>| {
                let w = (d, a.clone());
                (of(cx, &all, &w), of(cx, &few, &w))
            };
            let (kind, (yes, still), node) = match by {
                By::Code(f) => {
                    let mut w = by_id.get(f).cloned();
                    while let Some(Work::Checked(i) | Work::Read(i) | Work::ReadOwn(i) | Work::ByMode(i) | Work::Deferred(i)) = w {
                        w = Some(*i);
                    }
                    match w {
                        Some(Work::Fn(d, a) | Work::Apart(d, a)) => {
                            ("a function", instance(self, d, &a), Some(Node::Fn(d)))
                        }
                        Some(Work::Thunk(_, d, a)) => {
                            ("a thunk", instance(self, d, &a), Some(Node::Fn(d)))
                        }
                        // The any's own code: it has a way out where what an any holds may throw.
                        _ => {
                            let of = |c: &CanThrow| c.held || c.views || c.traps || c.texts;
                            ("glue", (of(&all), of(&few)), Some(Node::Held))
                        }
                    }
                }
                By::Method((d, s), m, a) => {
                    let quiet = matches!(self.hir.def(*m), Def::Fn(f) if f.is_async || f.is_generator);
                    let class = self.slot_class(*d, *s);
                    let r = match quiet {
                        true => (all.slots.contains(&(class, *s)), few.slots.contains(&(class, *s))),
                        false => instance(self, *m, a),
                    };
                    ("a class's slot", r, Some(Node::Slot(class, *s)))
                }
                By::Slot(d, s) => {
                    let r = (all.slots.contains(&(*d, *s)), few.slots.contains(&(*d, *s)));
                    ("an interface's slot", r, Some(Node::Slot(*d, *s)))
                }
                By::Value(t) => {
                    let r = (true, few.value(p, &mut self.types, *t));
                    ("a function value", r, None)
                }
                By::Await(t) => {
                    let r = (all.promise(p, &self.types, *t), few.promise(p, &self.types, *t));
                    ("an await", r, None)
                }
                By::Unknown => {
                    unknown += 1;
                    ("unknown", (true, true), None)
                }
            };
            let k = kinds.entry(kind).or_default();
            let lost = yes && !still;
            *k = (k.0 + 1, k.1 + usize::from(lost));
            if !lost {
                continue;
            }
            let shown = self.types.clone();
            let names = |t: TyId| type_text(p, &shown, t, 0);
            let (who, through, reason) = match (by, node) {
                (By::Value(t), _) => causes.of_value(*t, &mut self.types, &names),
                (By::Await(t), _) => (None, names(*t), "promise"),
                (_, Some(n @ Node::Fn(d))) => match all.why.contains_key(&n) {
                    true => causes.of(n, &names),
                    // By its type parameters, or as a closure by its type.
                    false => {
                        let of = all.closures.get(&d).copied();
                        let of = of.or_else(|| all.by.get(&d).and_then(|b| b.first().copied()));
                        match of {
                            Some(t) => causes.of_value(t, &mut self.types, &names),
                            None => (None, "?".into(), "other"),
                        }
                    }
                },
                (_, Some(n)) => causes.of(n, &names),
                (_, None) => (None, "?".into(), "other"),
            };
            *reasons.entry(reason).or_default() += 1;
            let who = who.map_or("(not found)".to_string(), |d| match p.def(d) {
                Def::Fn(f) => f.name.clone(),
                _ => "?".into(),
            });
            *blamed.entry((who, through, reason)).or_default() += 1;
        }
        eprintln!("throw-reach: calls with a way out {total}, of unknown callees {unknown}, lost {}", kinds.values().map(|k| k.1).sum::<usize>());
        for (kind, (n, lost)) in kinds {
            eprintln!("throw-reach:   through {kind}: {n}, lost {lost}");
        }
        for (reason, n) in reasons {
            eprintln!("throw-reach:   lost by {reason}: {n}");
        }
        let mut worst: Vec<_> = blamed.into_iter().collect();
        worst.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for ((who, through, reason), n) in worst.into_iter().take(20) {
            eprintln!("throw-reach:   {n} calls: {who} through {reason} {through}");
        }
    }
}

/// Type `t` in short.
fn type_text(p: &Program, types: &velt_sema::hir::TyTable, t: TyId, deep: u32) -> String {
    if deep > 4 {
        return "…".into();
    }
    let of = |t: TyId| type_text(p, types, t, deep + 1);
    let list = |ts: &[TyId]| ts.iter().map(|&t| of(t)).collect::<Vec<_>>().join(", ");
    match types.kind(t) {
        TyKind::FnPtr { params, ret, .. } => format!("({}) => {}", list(params), of(*ret)),
        TyKind::Array(e) => format!("{}[]", of(*e)),
        TyKind::Option(e, _) => format!("{}?", of(*e)),
        TyKind::Promise(v, _) => format!("Promise<{}>", of(*v)),
        TyKind::Adt(d, a) | TyKind::Dyn(d, a) => {
            let name = match p.def(*d) {
                Def::Adt(a) => a.name.as_str(),
                Def::Interface(i) => i.name.as_str(),
                Def::Enum(_) => "union",
                _ => "?",
            };
            let name = name.rsplit("::").next().unwrap_or(name);
            match a.is_empty() {
                true => name.to_string(),
                false => format!("{name}<{}>", list(a)),
            }
        }
        k => format!("{k:?}").chars().take(24).collect(),
    }
}
