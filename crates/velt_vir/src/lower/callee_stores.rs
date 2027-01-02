//! What a direct callee writes, with everything it calls (`Cx::stores_of`), and what the body of a
//! loop does (replaceable.rs says what is asked of it). Each function is scanned once; the answer
//! is the least fixpoint over the functions reached, so functions that call each other are told
//! apart like any others. A function that calls a function it is given (`xs.map(f)`) says which
//! argument that is, and each of its calls says what it gives (known_calls.rs).

use std::collections::hash_map::Entry;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::kept::About;
use super::known_calls::Held;
use super::record::{self, Said, Say};
use super::replaceable::{CalleeId, Scan};
use super::Cx;

/// std's functions that write only strings (the string core's hooks, std/lang/hooks/str_core.velt,
/// and the builder's functions std code calls directly), by qualified name: each writes no field
/// and runs no code of the program, though its body writes through addresses the scan can't name.
const STRING_WRITERS: [&str; 14] = [
    velt_common::std_hook!(str_append),
    velt_common::std_hook!(str_concat),
    velt_common::std_hook!(strbuf_new),
    velt_common::std_hook!(strbuf_adopt),
    velt_common::std_hook!(strbuf_finish),
    velt_common::std_hook!(str_push_text),
    velt_common::std_hook!(str_push_words),
    velt_common::std_hook!(str_push_byte),
    velt_common::std_hook!(inspect_str),
    velt_common::std_hook!(inspect_key),
    "std/lang/string/builder_push::pushText",
    "std/lang/string/builder_push::pushU8s",
    "std/lang/string/builder::commitBuilder",
    "std/lang/string/append::appendBytes",
];

/// std's functions that keep the objects a deep comparison is in (std/lang/hooks/deep_eq.velt), by
/// qualified name: they are given addresses, and write words of blocks of their own alone. So a
/// comparison that runs no code of the program is lent the objects it compares.
const PAIR_KEEPERS: [&str; 2] = [
    velt_common::std_hook!(deep_eq_enter),
    velt_common::std_hook!(deep_eq_leave),
];

/// The modules of std's string core.
const STRING_CORE: &str = "std/lang/string/";

/// A callee that writes more field names than this counts as writing anything: it can hardly help,
/// and each caller on a long chain would copy the names of those below it.
const MAX_STORES: usize = 64;

/// More functions reached than this, and the callee counts as writing anything.
const MAX_REACHED: usize = 256;

/// The id of a loop's body, which no call reaches.
const BODY: u32 = u32::MAX;

/// What a function writes, with what it calls.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Stores {
    names: FxHashSet<String>,
    tuples: bool,
    /// An element of an array that holds something to release may be replaced or removed.
    arrays: bool,
    /// It calls a closure whose body is known, which may assign a variable it captures.
    closures: bool,
    /// It runs code that isn't known, which may write what loose code does (loose.rs).
    unknown: bool,
    /// It may run a `dispose` of std's (`Scan::ends`).
    ends: bool,
    /// The arguments of its own it calls, by position.
    params: u64,
}

impl Say for Stores {
    fn say(&self) -> Said {
        let mut names: Vec<&String> = self.names.iter().collect();
        names.sort();
        let flags = (self.tuples, self.closures, self.params);
        Said::List(vec![
            names.say(),
            flags.say(),
            (self.arrays, self.unknown, self.ends).say(),
        ])
    }
}

impl Stores {
    pub(super) fn writes(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub(super) fn tuples(&self) -> bool {
        self.tuples
    }

    pub(super) fn arrays(&self) -> bool {
        self.arrays || self.unknown || self.ends
    }

    pub(super) fn closures(&self) -> bool {
        self.closures || self.unknown || self.ends
    }

    pub(super) fn unknown(&self) -> bool {
        self.unknown
    }

    pub(super) fn ends(&self) -> bool {
        self.ends
    }

    /// Add what a callee writes; its arguments are the call's to tell.
    fn add(&mut self, other: &Stores) -> bool {
        let flags = |s: &Stores| {
            let may = (s.tuples, s.arrays, s.closures, s.unknown, s.ends);
            (s.names.len(), may)
        };
        let before = flags(self);
        self.names.extend(other.names.iter().cloned());
        self.tuples |= other.tuples;
        self.arrays |= other.arrays;
        self.closures |= other.closures;
        self.unknown |= other.unknown;
        self.ends |= other.ends;
        before != flags(self)
    }
}

/// A function reached: what it writes so far, and its calls with what each is given.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Node {
    stores: Stores,
    calls: Vec<(CalleeId, Vec<Option<Held>>)>,
}

impl Cx<'_> {
    /// What `callee` writes; `None` when it runs code the scan can't see, a function it is given
    /// included.
    pub(super) fn stores_of(&mut self, callee: CalleeId) -> Option<Rc<Stores>> {
        self.summary_of(callee).filter(|s| s.params == 0)
    }

    /// The same with the arguments it calls (`Stores::params`). Memoized.
    pub(super) fn summary_of(&mut self, callee: CalleeId) -> Option<Rc<Stores>> {
        self.note_reader(About::Stores(callee.0));
        let of = record::on().then(|| self.callees[callee.0 as usize].clone());
        record::answer("stores", of, |_| self.find_summary_of(callee))
    }

    /// [`Self::summary_of`], asked for no function being built.
    pub(super) fn find_summary_of(&mut self, callee: CalleeId) -> Option<Rc<Stores>> {
        if let Some(s) = self.callee_stores.get(&callee.0) {
            return s.clone();
        }
        let s = self
            .scan_callee(callee)
            .and_then(|n| self.reach(callee, n, &[]))
            .map(Rc::new);
        self.callee_stores.insert(callee.0, s.clone());
        s
    }

    /// What the body of a loop writes, with what it calls; `None` as for [`Self::stores_of`]. A
    /// value it drops may run a `dispose`, as in a callee. A function its own function was given
    /// may be any.
    pub(super) fn stores_of_block(&mut self, b: &hir::Block, targs: &[TyId]) -> Option<Rc<Stores>> {
        self.stores_of_rest(&b.stmts, b.value.as_deref(), targs, None)
    }

    /// The same of the statements `stmts` and the value `value` after them: the rest of a block.
    /// More expressions than `budget` count as writing anything.
    pub(super) fn stores_of_rest(
        &mut self,
        stmts: &[hir::Stmt],
        value: Option<&hir::Expr>,
        targs: &[TyId],
        budget: Option<u32>,
    ) -> Option<Rc<Stores>> {
        let first = stmts.first().map(|s| s.span);
        let at = first.or(value.map(|e| e.span));
        // What it calls may be known already: the answer is what the function goes by.
        record::answer("stores_of_rest", (at, stmts.len(), targs, budget), |_| {
            self.find_stores_of_rest(stmts, value, targs, budget)
        })
    }

    fn find_stores_of_rest(
        &mut self,
        stmts: &[hir::Stmt],
        value: Option<&hir::Expr>,
        targs: &[TyId],
        budget: Option<u32>,
    ) -> Option<Rc<Stores>> {
        let mut s = Scan::of_callee(targs.to_vec());
        s.budget = budget;
        self.scan_rest(stmts, value, &mut s);
        let node = self.node(s)?;
        let s = self.reach(CalleeId::of(BODY), node, targs)?;
        (s.params == 0).then(|| Rc::new(s))
    }

    /// The fixpoint for `root`, whose own scan is `node` (`targs`: a loop body's type arguments).
    /// Every function reached is then known in full.
    fn reach(&mut self, root: CalleeId, node: Node, targs: &[TyId]) -> Option<Stores> {
        let mut nodes: FxHashMap<CalleeId, Node> = FxHashMap::default();
        let mut order = vec![root];
        nodes.insert(root, node);
        loop {
            let mut changed = false;
            let mut at = 0;
            while at < order.len() {
                let id = order[at];
                at += 1;
                let mut calls = nodes[&id].calls.clone();
                let mut k = 0;
                while k < calls.len() {
                    let (c, fns) = calls[k].clone();
                    k += 1;
                    if let Entry::Vacant(new) = nodes.entry(c) {
                        // A body's answer is kept nowhere: whoever asks reads those it is made of.
                        if root.0 == BODY {
                            self.note_reader(About::Stores(c.0));
                        }
                        // Known in full already: its calls are in what it writes.
                        let n = match self.callee_stores.get(&c.0) {
                            Some(s) => Node {
                                stores: (**s.as_ref()?).clone(),
                                calls: vec![],
                            },
                            None => self.scan_callee(c)?,
                        };
                        new.insert(n);
                        order.push(c);
                        changed = true;
                        if order.len() > MAX_REACHED {
                            return None;
                        }
                    }
                    let inner = nodes[&c].stores.clone();
                    let me = nodes.get_mut(&id)?;
                    changed |= me.stores.add(&inner);
                    if me.stores.names.len() > MAX_STORES {
                        return None;
                    }
                    for i in (0..64).filter(|i| inner.params >> i & 1 == 1) {
                        match fns.get(i).copied().flatten()? {
                            Held::Param(j) if j < 64 => {
                                changed |= me.stores.params >> j & 1 == 0;
                                me.stores.params |= 1 << j;
                            }
                            Held::Param(_) => return None,
                            // Run as a call of this function's, given what is not known.
                            Held::Closure(d) => {
                                me.stores.closures = true;
                                // A closure has the type arguments of the function it is in.
                                let of = match id.0 {
                                    BODY => targs.to_vec(),
                                    n => self.callees[n as usize].1.clone(),
                                };
                                let call = (self.callee_id(d, &of), vec![]);
                                if !me.calls.contains(&call) {
                                    me.calls.push(call.clone());
                                    calls.push(call);
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
            if !changed {
                let out = nodes.remove(&root).map(|n| n.stores);
                for (id, n) in nodes {
                    let known = self.callee_stores.entry(id.0);
                    known.or_insert_with(|| Some(Rc::new(n.stores)));
                }
                return out;
            }
        }
    }

    /// The callees whose own code is one of the definitions `again`, which may do something else
    /// now, scanned again: does each do the same?
    pub(super) fn scan_callees_again(&mut self, again: &[hir::DefId]) -> bool {
        let mut ids: Vec<u32> = self.callee_nodes.keys().copied().collect();
        ids.retain(|&c| {
            let (def, targs) = self.callees[c as usize].clone();
            let code = self.code_of(def, targs).map_or(def, |(code, _)| code);
            [def, code].iter().any(|d| again.binary_search(d).is_ok())
        });
        ids.sort_unstable();
        let mut same = true;
        for id in ids {
            let was = self.callee_nodes.remove(&id);
            let now = self.scan_callee(CalleeId::of(id));
            same &= was == Some(now);
        }
        same
    }

    /// Every callee's own scan is what its code does now.
    #[cfg(debug_assertions)]
    pub(super) fn assert_callees(&mut self) {
        let known: Vec<u32> = self.callee_nodes.keys().copied().collect();
        for id in known {
            let was = self.callee_nodes.remove(&id);
            let now = self.scan_callee(CalleeId::of(id));
            assert!(was == Some(now), "ICE: reread: a callee's own scan");
        }
    }

    /// One function's own scan, made once; `None` when it runs code the scan can't see. A generated
    /// function is what was generated for the instance ([`Self::code_of`]).
    fn scan_callee(&mut self, callee: CalleeId) -> Option<Node> {
        if let Some(node) = self.callee_nodes.get(&callee.0) {
            return node.clone();
        }
        let (def, targs) = self.callees[callee.0 as usize].clone();
        let (def, targs) = self.code_of(def, targs)?;
        // The types made are of that function's code: what may hold both nothings depends on it
        // (`Cx::keeps_nothings_apart`).
        let caller = self.cur_def.replace(def);
        let node = self.scan_def(def, targs);
        self.cur_def = caller;
        self.callee_nodes.insert(callee.0, node.clone());
        node
    }

    fn scan_def(&mut self, def: hir::DefId, targs: Vec<TyId>) -> Option<Node> {
        let nothing = || Node {
            stores: Stores::default(),
            calls: vec![],
        };
        let f = match self.hir.def(def) {
            // std's string core and builder: they write string buffers only, through the
            // builder they are handed, and run none of the program's code (as the runtime's
            // builder externs they replace).
            hir::Def::Fn(f)
                if STRING_WRITERS.contains(&f.name.as_str())
                    || PAIR_KEEPERS.contains(&f.name.as_str()) =>
            {
                return Some(nothing());
            }
            // Nor can any other function of it that is given only texts and numbers.
            hir::Def::Fn(f)
                if f.name.starts_with(STRING_CORE)
                    && f.captures.is_empty()
                    && (f.params.iter()).all(|p| {
                        let t = f.body.locals[p.local.0 as usize].ty;
                        self.holds_text_or_number(t, &targs)
                    }) =>
            {
                return Some(nothing());
            }
            hir::Def::Fn(f) if !f.is_async && !f.is_generator => f,
            hir::Def::ExternFn(x) if !x.is_async => {
                let takes_fn = x.params.iter().any(|&p| {
                    matches!(self.raw_kind(p), TyKind::FnPtr { .. } | TyKind::Closure(_))
                });
                // It may change an array it is given.
                let arrays = !(x.params.iter()).all(|&p| self.holds_text_or_number(p, &targs));
                return (!takes_fn).then(|| Node {
                    stores: Stores {
                        arrays,
                        ..Stores::default()
                    },
                    calls: vec![],
                });
            }
            _ => return None,
        };
        let mut s = Scan::of_callee(targs);
        // What it captured or was lent it does not drop.
        let lent: FxHashSet<u32> = (f.captures.iter().map(|c| c.inner.0))
            .chain(
                f.params
                    .iter()
                    .filter(|p| matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut))
                    .map(|p| p.local.0),
            )
            .collect();
        // A function value it makes is looked at where it is made (`scan_stmt`).
        let taken = |i: usize| f.params.iter().any(|p| p.local.0 as usize == i);
        for (i, l) in f.body.locals.iter().enumerate() {
            let made = !taken(i) && matches!(self.raw_kind(l.ty), TyKind::FnPtr { .. });
            if !made && !lent.contains(&(i as u32)) {
                let t = self.subst(l.ty, &s.targs);
                self.note_drop(t, &mut s);
            }
        }
        self.scan_block(&f.body.block, &mut s);
        self.node(s)
    }

    fn node(&mut self, s: Scan) -> Option<Node> {
        if s.opaque || s.keyed {
            return None;
        }
        let calls = (s.calls.into_iter())
            .map(|c| (self.callee_id(c.def, &c.targs), c.fns))
            .collect();
        Some(Node {
            stores: Stores {
                names: s.names.into_iter().chain(s.moved).collect(),
                tuples: s.tuples,
                arrays: s.arrays,
                closures: s.closures,
                unknown: s.unknown,
                ends: s.ends,
                params: s.params,
            },
            calls,
        })
    }
}

impl Cx<'_> {
    /// Of a call of `callee` with `args` arguments, those that may reach a function value
    /// (`velt_sema::value_params`).
    pub(super) fn value_param_bits(&mut self, callee: CalleeId, args: usize) -> u64 {
        let def = self.callees[callee.0 as usize].0;
        self.note_reader(About::Reaches(def, args as u32));
        self.value_param_bits_of(def, args)
    }

    /// [`Self::value_param_bits`] of a call of `def`.
    pub(super) fn value_param_bits_of(&mut self, def: DefId, args: usize) -> u64 {
        record::answer("value_params", (def, args), |o| {
            let hir = self.hir;
            let of = || Rc::new(velt_sema::value_params::of_program(hir.program(o)));
            let params = self.value_params.get_or_insert_with(of);
            params.of_args(def, args)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Stores;

    /// What a callee adds to a caller looked at before it has the caller's callers looked at again
    /// (`reach`), whatever it is: each thing a function may do counts as a change, once.
    #[test]
    fn each_thing_a_callee_adds_is_a_change() {
        let one = |set: fn(&mut Stores)| {
            let mut s = Stores::default();
            set(&mut s);
            s
        };
        let things = [
            one(|s| s.names.extend(["field".to_string()])),
            one(|s| s.tuples = true),
            one(|s| s.arrays = true),
            one(|s| s.closures = true),
            one(|s| s.unknown = true),
            one(|s| s.ends = true),
        ];
        for (i, thing) in things.iter().enumerate() {
            let mut caller = Stores::default();
            assert!(caller.add(thing), "thing {i}");
            assert!(!caller.add(thing), "thing {i}, again");
            assert!(caller == *thing, "thing {i}");
        }
    }
}
