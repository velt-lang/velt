//! A local that was the name of a part of another value (`let xs = this.xs;`) and is given a new one
//! (`xs = xs.filter(…);`): what is changed by its name then is no part of the other value. Only where
//! every way to the change gives it a new one, and nothing gives it the part again, or puts the new
//! value where the part was (`this.xs = xs;`), in between; else it counts as the part, as it may be.

use rustc_hash::FxHashSet;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::fresh_returns::fresh_value;
use crate::hir::{Def, DefId, Expr, ExprKind as E, LocalId, StmtKind as S};

use super::super::touched::{any_element, is_any, Given};
use super::super::unshared;
use super::{Access, Flow, Node, Walk, Whose, START};

/// What a change by a local's name is made to ([`Flow::newness`]).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum New {
    /// What the local was named as, or what may be that.
    No,
    /// A new value itself: one of its own fields or elements.
    Itself,
    /// What a new value holds: a copy (`[...xs]`, `xs.filter(…)`, `{ ...p }`) holds what the old one does.
    Holder,
}

/// What happens to the locals that are named as parts of other values.
#[derive(Default)]
pub(super) struct Renewed {
    /// Where each is declared.
    named: Vec<(LocalId, Node)>,
    /// Where one is given a new value, and where another one.
    new: Vec<(LocalId, Node)>,
    other: Vec<(LocalId, Node)>,
    /// Where any other local is given a new value.
    anew: Vec<(LocalId, Node)>,
    /// Those of all these new values that hold nothing that was there before (`new C()`).
    whole: FxHashSet<Node>,
    /// Where one goes as a whole to something that may keep it.
    given: Vec<(LocalId, Node)>,
    /// Those a closure captures, which may assign them, or keep what they were.
    captured: FxHashSet<LocalId>,
}

/// Is `value` a new one: also what a block fills that it declares as one (`[...xs, 9]`)?
fn made_here(cx: &Ctx, value: &Expr) -> bool {
    let value = unshared(value);
    if fresh_value(cx, value) {
        return true;
    }
    let E::Block(b) = &value.kind else {
        return false;
    };
    let Some(E::Local(t, _)) = b.value.as_ref().map(|v| &v.kind) else {
        return false;
    };
    (b.stmts.iter()).any(|s| match &s.kind {
        S::Let { local, init } => local == t && init.as_ref().is_some_and(|i| fresh_value(cx, i)),
        _ => false,
    })
}

/// Does the new value `value` hold nothing but what is made for it: `new C(1)`, `{ n: 0, xs: [] }`?
pub(in super::super) fn holds_nothing(value: &Expr) -> bool {
    let all = |list: &[Expr]| list.iter().all(holds_nothing);
    match &value.kind {
        E::New { args, .. } | E::ArrayLit(args) | E::AdtLit { fields: args, .. } => all(args),
        E::ToDyn { expr: x, .. } | E::Upcast(x) | E::WrapSome(x) => holds_nothing(x),
        E::Lit(_) => true,
        _ => false,
    }
}

impl Flow {
    /// Local `l` is declared at node `at` as the part `of` a value.
    pub(super) fn names(&mut self, l: LocalId, of: (Whose, Vec<String>), at: Option<Node>) {
        self.parts.insert(l, of);
        self.renewed.named.extend(at.map(|n| (l, n)));
    }

    /// Local `l` is declared as a copy of the array `of`, with the same elements.
    pub(super) fn copies(&mut self, l: LocalId, of: (Whose, Vec<String>), at: Option<Node>) {
        if at.is_some() {
            self.copies.insert(l, of);
        }
    }

    /// [`from`](Self::from), where `w` is, or is an element of, a copy of an array in `v`, and the change is
    /// made `levels` steps in: what an element of the copy holds. Only where the copy has the elements
    /// it was made with, and no name on the way is given another value.
    pub(super) fn by_copy(
        &self,
        v: Whose,
        (mut w, a): (Whose, &Access),
        mut levels: usize,
    ) -> Option<Vec<String>> {
        let mut out = a.fields.clone();
        for _ in 0..8 {
            if w == v {
                return Some(out);
            }
            let Whose::Local(x) = w else { return None };
            if self.reassigned(x) {
                return None;
            }
            let (of, before) = match self.parts.get(&x) {
                Some(part) => part,
                None => {
                    if let Some(f) = out.first_mut() {
                        *f = any_element(None);
                    }
                    (self.copies.get(&x)).filter(|_| levels > 1 && self.keeps_elements(x))?
                }
            };
            out.splice(0..0, before.iter().cloned());
            levels += before.len();
            w = *of;
        }
        None
    }

    /// Of a change found through a copy, or (`each`) by a callback: is no name on the way to `w` given another
    /// value? What it holds may be new then. Of another change the names tell (`newness`).
    pub(super) fn steady(&self, mut w: Whose, each: bool) -> bool {
        let (mut asked, mut same) = (each, true);
        for _ in 0..8 {
            let Whose::Local(x) = w else { break };
            asked |= self.of_copies.contains(&x);
            same &= !self.reassigned(x);
            match self.parts.get(&x).or_else(|| self.copies.get(&x)) {
                Some((of, _)) => w = *of,
                None => break,
            }
        }
        same || !asked
    }

    /// Is the part `fields` of a value found by the name of a part (`const r = xs[0];`), a copy or a method that
    /// gives an element ([`Part::added`])? `w`: what it is changed by.
    pub(super) fn is_added(&self, mut w: Whose, fields: &[String]) -> bool {
        for _ in 0..8 {
            let Whose::Local(x) = w else { break };
            if self.by_name.contains(&x) || self.of_copies.contains(&x) {
                return true;
            }
            match self.parts.get(&x).or_else(|| self.copies.get(&x)) {
                Some((of, _)) if !self.copies.contains_key(&x) => w = *of,
                Some(_) => return true,
                None => break,
            }
        }
        fields.iter().any(|f| is_any(f))
    }

    /// The place that is read or changed at `span` is written as `fields`.
    pub(super) fn writes_path(&mut self, span: Span, fields: Vec<String>) {
        let same = self.paths.entry(span).or_insert_with(|| fields.clone()) == &fields;
        if !same {
            // Of two at one span none is told.
            self.paths.insert(span, vec![]);
        }
    }

    /// Is `w` changed in a loop over a copy of an array, which runs where that has an element?
    pub(super) fn by_loop(&self, mut w: Whose) -> bool {
        let (mut looped, mut copied) = (false, false);
        for _ in 0..8 {
            let Whose::Local(x) = w else { break };
            looped |= self.looped.contains(&x);
            copied |= self.of_copies.contains(&x) || self.copies.contains_key(&x);
            match self.parts.get(&x).or_else(|| self.copies.get(&x)) {
                Some((of, _)) => w = *of,
                None => break,
            }
        }
        looped && copied
    }

    /// Does the array in local `l` have the elements it was made with: nothing puts others in, or has it
    /// by another name?
    fn keeps_elements(&self, l: LocalId) -> bool {
        let v = Whose::Local(l);
        let own = |fields: &[String], method: bool| fields.len() + usize::from(method) < 2;
        let stored = self
            .stores
            .iter()
            .any(|(w, a, _)| *w == v && own(&a.fields, a.method));
        let reads = self.reads.get(&v).into_iter().flatten();
        let given = reads
            .into_iter()
            .any(|a| a.into.is_some() && a.fields.is_empty());
        let named = (self.parts.values()).any(|(w, fields)| *w == v && fields.is_empty());
        let kept = self.kept.iter().any(|(w, _)| *w == v);
        !stored && !given && !named && !kept && !self.unknown.contains_key(&v)
    }

    /// Local `l` was assigned `value`, at node `at`.
    pub(super) fn renews(&mut self, cx: &Ctx, l: Option<LocalId>, value: &Expr, at: Option<Node>) {
        let Some(l) = l else { return };
        let r = &mut self.renewed;
        let list = match (self.parts.contains_key(&l), made_here(cx, value)) {
            (true, true) => &mut r.new,
            (true, false) => &mut r.other,
            (false, true) => &mut r.anew,
            (false, false) => return,
        };
        list.extend(at.map(|n| (l, n)));
        r.whole.extend(at.filter(|_| holds_nothing(value)));
    }

    /// The locals with the new values of its own that the body changes at `span` by the name of local `l`, at
    /// `fields` of it (`o = new C(); o.n++`), each with the fields from it on, and whether it was made of
    /// nothing that was there before; `None` where one may be another value.
    pub(in super::super) fn changed_new(
        &self,
        l: LocalId,
        span: Span,
        fields: &[String],
    ) -> Option<Vec<(LocalId, Vec<String>, bool)>> {
        let v = Whose::Local(l);
        let at = |list: Option<&Vec<Access>>| -> Vec<Node> {
            let all = list.into_iter().flatten();
            all.filter(|a| a.span == span).map(|a| a.at).collect()
        };
        let stores = self.stores.iter();
        let mut nodes: Vec<Node> = (stores.filter(|(w, a, _)| *w == v && a.span == span))
            .map(|x| x.1.at)
            .collect();
        nodes.extend(at(self.reads.get(&v)));
        nodes.extend(at(self.unknown.get(&v)));
        if nodes.is_empty() {
            return None;
        }
        nodes
            .into_iter()
            .map(|n| self.new_base(l, n, fields))
            .collect()
    }

    /// The local that has the new value which `fields` of local `l` are in at node `at`: `l`, or what it is
    /// a part of.
    fn new_base(
        &self,
        mut l: LocalId,
        mut at: Node,
        fields: &[String],
    ) -> Option<(LocalId, Vec<String>, bool)> {
        let mut fields = fields.to_vec();
        for _ in 0..8 {
            let list = match self.newness(Whose::Local(l), at, 1) {
                New::Itself => Some(&self.renewed.new),
                _ => self.given_anew(l, at),
            };
            if let Some(mut given) = list.map(|x| x.iter().filter(|x| x.0 == l).peekable()) {
                given.peek()?;
                let whole = given.all(|x| self.renewed.whole.contains(&x.1));
                return Some((l, fields, whole));
            }
            let (Whose::Local(of), before) = self.parts.get(&l)? else {
                return None;
            };
            at = (self.renewed.named.iter()).rfind(|x| x.0 == l)?.1;
            fields.splice(0..0, before.iter().cloned());
            l = *of;
        }
        None
    }

    /// Where local `l`, no part of another value, is given new values, if every way to node `at` has one.
    fn given_anew(&self, l: LocalId, at: Node) -> Option<&Vec<(LocalId, Node)>> {
        let r = &self.renewed;
        let new: Vec<Node> = (r.anew.iter()).filter(|x| x.0 == l).map(|x| x.1).collect();
        let given = self.writes.get(&Whose::Local(l)).into_iter().flatten();
        let others = (given
            .filter(|(w, _)| w.fields.is_empty())
            .map(|(w, _)| w.at))
        .filter(|n| !new.contains(n));
        let part: Vec<Node> = [START]
            .into_iter()
            .chain(others)
            .chain(self.part_again(l))
            .collect();
        let seen = self.walk(Walk {
            from: &part,
            stop: &new,
            cut: &[],
        });
        (!new.is_empty() && !r.captured.contains(&l) && !seen[at]).then_some(&r.anew)
    }

    /// `fields` of `v` go at node `at` to what may keep them.
    pub(super) fn gives(&mut self, v: Whose, fields: &[String], at: Option<Node>) {
        if let (Whose::Local(l), true) = (v, fields.is_empty()) {
            self.renewed.given.extend(at.map(|n| (l, n)));
        }
    }

    /// [`gives`](Self::gives) of argument `i` of a call that does `what` with it: not one that only reads
    /// it, nor what a method is called on.
    pub(super) fn gives_to(
        &mut self,
        what: &Given,
        i: usize,
        (v, fields): (Whose, &[String]),
        at: Option<Node>,
    ) {
        if i > 0 && !matches!(what, Given::Read(_)) {
            self.gives(v, fields, at);
        }
    }

    /// Closure `k` is made.
    pub(super) fn makes(&mut self, cx: &Ctx, k: DefId) {
        if let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] {
            let outer = f.captures.iter().map(|c| c.outer);
            self.renewed.captured.extend(outer);
        }
    }

    /// Is local `w` at node `at`, changed `levels` steps in, a new value on every way there, or was what it
    /// is a part of where it got its name?
    pub(super) fn newness(&self, mut w: Whose, mut at: Node, mut levels: usize) -> New {
        for _ in 0..8 {
            let Whose::Local(l) = w else { return New::No };
            let r = &self.renewed;
            let mut named = (r.named.iter()).filter(|x| x.0 == l).map(|x| x.1);
            let new: Vec<Node> = r.new.iter().filter(|x| x.0 == l).map(|x| x.1).collect();
            if !new.is_empty() {
                let part = named.chain(self.part_again(l)).collect::<Vec<_>>();
                let seen = self.walk(Walk {
                    from: &part,
                    stop: &new,
                    cut: &[],
                });
                // (Another name of it may be declared right where it is new.)
                let is = !r.captured.contains(&l) && (!seen[at] || new.contains(&at));
                return match levels {
                    _ if !is => New::No,
                    0 | 1 => New::Itself,
                    _ => New::Holder,
                };
            }
            let (Some((of, before)), Some(n)) = (self.parts.get(&l), named.next_back()) else {
                return New::No;
            };
            levels += before.len();
            (w, at) = (*of, n);
        }
        New::No
    }

    /// Where local `l` may be a part of another value from: it is given something that isn't new, or it,
    /// or another name of it, goes to what may keep it.
    fn part_again(&self, l: LocalId) -> impl Iterator<Item = Node> + '_ {
        let same = move |x: LocalId| {
            let mut x = x;
            for _ in 0..8 {
                match self.parts.get(&x) {
                    _ if x == l => return true,
                    Some((Whose::Local(of), _)) => x = *of,
                    _ => return false,
                }
            }
            false
        };
        let other = (self.renewed.other.iter()).filter(move |x| x.0 == l);
        let given = (self.renewed.given.iter()).filter(move |x| same(x.0));
        other.chain(given).map(|x| x.1)
    }
}
