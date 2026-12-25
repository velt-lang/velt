//! Object literals whose object only has its fields read (#6344). `open({ ...defaults, port })`
//! with `open(o: Options)` makes an `Options` without what else `defaults` has: nothing tells that
//! while `open` reads `o.host` and gives `o` to functions that do the same. Such a literal is no copy
//! to check ([`super::check`]), whatever the program prints elsewhere.
//!
//! An object is followed from the literal, a variable or the result of a function ([`Node`]) into
//! what it is used for: the parameter of a function that is known (a declared one, a method, a
//! constructor, a `const` that is a function), a `const`, a closure that captures it, the result of the
//! function that returns it. Any other use of the whole object (stored, printed, spread, converted,
//! compared, assigned) may be a look, and the check goes by the types as for any copy. Each body is
//! walked once, for all of its variables.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::call_local::fn_def;
use super::{Copy, Seen};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    BinOp, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, TyId, UnOp,
};
use crate::visit_ref::{self, Visit};

/// Where the object may be.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node {
    /// A literal that is asked about.
    Lit(Span),
    Local(DefId, LocalId),
    /// What a function returns.
    Ret(DefId),
    /// A function used as a value: where it goes, calls of it can't be followed.
    Fun(DefId),
    Global(DefId),
}

/// The literals among `copies` of which only fields are read (module docs).
pub(super) fn read_only(cx: &Ctx, copies: &[Copy], seen: &[(TyId, Span, Seen)]) -> FxHashSet<Span> {
    let wanted: FxHashSet<Span> = (copies.iter().filter(|c| c.literal))
        .map(|c| c.span)
        .collect();
    if wanted.is_empty() {
        return wanted;
    }
    let spread = |s: &&(TyId, Span, Seen)| matches!(s.2, Seen::Spread(None));
    let mut flow = Flow {
        cx,
        f: DefId(u32::MAX),
        spreads: seen.iter().filter(spread).map(|s| s.1).collect(),
        functions: FxHashMap::default(),
        outer: FxHashMap::default(),
        assigned: FxHashSet::default(),
        uses: FxHashMap::default(),
        to: FxHashMap::default(),
        wanted,
    };
    let mut todo = cx.defs_holding(flow.wanted.iter().copied());
    // What the variables of all of them hold comes first: a function may be called before it.
    let mut known: FxHashSet<usize> = todo.iter().copied().collect();
    flow.functions_of(&todo);
    while let Some(i) = todo.pop() {
        flow.walk(i);
        // A function of std's is walked once an object is given to it.
        if todo.is_empty() {
            let given = flow.to.values().flatten().filter_map(|n| match n {
                Node::Local(d, _) | Node::Ret(d) => Some(d.0 as usize),
                _ => None,
            });
            todo.extend(given.filter(|d| known.insert(*d)));
            flow.functions_of(&todo);
        }
    }
    flow.only_read()
}

struct Flow<'a> {
    cx: &'a Ctx<'a>,
    /// The function being walked.
    f: DefId,
    wanted: FxHashSet<Span>,
    /// The spreads into an object of no known type.
    spreads: FxHashSet<Span>,
    /// The variables declared as a function.
    functions: FxHashMap<(DefId, LocalId), DefId>,
    /// The function each closure is in.
    outer: FxHashMap<DefId, DefId>,
    /// The variables that are assigned to.
    assigned: FxHashSet<(DefId, LocalId)>,
    /// How often each is used, and how many of those uses are followed or only read a field.
    uses: FxHashMap<Node, (u32, u32)>,
    to: FxHashMap<Node, Vec<Node>>,
}

impl Flow<'_> {
    /// Notes the variables of `bodies` that are functions, and those assigned to.
    fn functions_of(&mut self, bodies: &[usize]) {
        for &i in bodies {
            if let Some(Some(Def::Fn(f))) = self.cx.defs.get(i) {
                self.f = DefId(i as u32);
                visit_ref::block(&f.body.block, &mut Functions(self));
            }
        }
        // A closure that assigns a variable it captures assigns the one around.
        let mut todo: Vec<_> = self.assigned.iter().copied().collect();
        while let Some(at) = todo.pop() {
            if let Some(o) = self.around(at).filter(|o| self.assigned.insert(*o)) {
                todo.push(o);
            }
        }
    }

    /// The variable that a closure's `at` captures.
    fn around(&self, at: (DefId, LocalId)) -> Option<(DefId, LocalId)> {
        let captures = &fn_def(self.cx, at.0)?.captures;
        let c = captures.iter().find(|c| c.inner == at.1)?;
        Some((*self.outer.get(&at.0)?, c.outer))
    }

    fn walk(&mut self, i: usize) {
        crate::check_work::add_left_out(1);
        let Some(Some(Def::Fn(f))) = self.cx.defs.get(i) else {
            return;
        };
        self.f = DefId(i as u32);
        visit_ref::block(&f.body.block, self);
        if let Some(v) = &f.body.block.value {
            self.returned(v);
        }
    }

    /// The literals none of whose places has another use.
    fn only_read(self) -> FxHashSet<Span> {
        let mut from: FxHashMap<Node, Vec<Node>> = FxHashMap::default();
        for (a, bs) in &self.to {
            bs.iter().for_each(|b| from.entry(*b).or_default().push(*a));
        }
        let mut other: Vec<Node> = (self.uses.iter())
            .filter(|(_, (all, fine))| all != fine)
            .map(|(n, _)| *n)
            .collect();
        let mut seen: FxHashSet<Node> = other.iter().copied().collect();
        while let Some(n) = other.pop() {
            let before = from.get(&n).into_iter().flatten();
            other.extend(before.filter(|b| seen.insert(**b)));
        }
        (self.wanted.into_iter())
            .filter(|s| {
                let n = Node::Lit(*s);
                self.uses.contains_key(&n) && !seen.contains(&n)
            })
            .collect()
    }

    /// The places the value of `e` may come from.
    fn nodes(&self, e: &Expr, out: &mut Vec<Node>) {
        match &e.kind {
            E::Local(l, _) => out.push(Node::Local(self.f, *l)),
            E::Global(d) => out.push(Node::Global(*d)),
            E::Closure(d) | E::FnRef(d, _) => out.push(Node::Fun(*d)),
            E::AdtLit { .. } if self.wanted.contains(&e.span) => out.push(Node::Lit(e.span)),
            E::Call { callee, .. } => out.extend(self.callee(callee).map(Node::Ret)),
            E::UnwrapSome(x, _) | E::WrapSome(x) | E::Await(x) => self.nodes(x, out),
            E::UnwrapVariant { expr: x, .. } => self.nodes(x, out),
            E::Block(b) => b.value.iter().for_each(|v| self.nodes(v, out)),
            E::If { then, els, .. } => {
                self.nodes(then, out);
                self.nodes(els, out);
            }
            E::Match { arms, .. } => arms.iter().for_each(|a| self.nodes(&a.body, out)),
            _ => {}
        }
    }

    /// `e` is used in a way that tells nothing of the object but a field.
    fn fine(&mut self, e: &Expr) {
        let mut from = vec![];
        self.nodes(e, &mut from);
        for n in from {
            self.uses.entry(n).or_default().1 += 1;
        }
    }

    /// The value of `e` goes to `to`.
    fn goes(&mut self, e: &Expr, to: Node) {
        let mut from = vec![];
        self.nodes(e, &mut from);
        for n in from {
            self.uses.entry(n).or_default().1 += 1;
            self.to.entry(n).or_default().push(to);
        }
    }

    /// The function being walked returns `e`. A method may be called through an interface.
    fn returned(&mut self, e: &Expr) {
        let d = self.f;
        if fn_def(self.cx, d).is_some_and(|f| f.self_ty.is_none() && !f.is_generator) {
            self.goes(e, Node::Ret(d));
            let to = self.to.entry(Node::Ret(d)).or_default();
            if !to.contains(&Node::Fun(d)) {
                to.push(Node::Fun(d));
            }
        }
    }

    fn callee(&self, c: &Callee) -> Option<DefId> {
        match c {
            Callee::Def(d, _) => Some(*d),
            Callee::Indirect(c) => self.function(c),
            _ => None,
        }
    }

    /// The function `c` is: a closure, or a `const` that is one, here or in a function around.
    fn function(&self, c: &Expr) -> Option<DefId> {
        match &c.kind {
            E::Closure(d) | E::FnRef(d, _) => Some(*d),
            E::Global(g) => match self.cx.info.get(g.0 as usize)? {
                DefInfo::Global(g) if !g.mutable => self.function(g.init.as_ref()?),
                _ => None,
            },
            E::Local(l, _) => {
                let mut at = (self.f, *l);
                loop {
                    if self.assigned.contains(&at) {
                        return None;
                    }
                    if let Some(d) = self.functions.get(&at) {
                        return Some(*d);
                    }
                    at = self.around(at)?;
                }
            }
            _ => None,
        }
    }

    /// The variable of `d` that argument `i` goes to. A generated function (what `JSON.stringify`
    /// gives the value to) has no body yet: it looks at the whole of what it is given.
    fn param(&self, d: DefId, i: usize) -> Option<Node> {
        let to = fn_def(self.cx, d)?;
        if self.cx.generator_of(d).is_some() {
            return None;
        }
        let p = to.params.get(to.captures.len() + i)?;
        Some(Node::Local(d, p.local))
    }

    fn given(&mut self, d: DefId, args: &[Expr], before: usize) {
        for (i, a) in args.iter().enumerate() {
            if let Some(p) = self.param(d, before + i) {
                self.goes(a, p);
            }
        }
    }
}

impl Visit for Flow<'_> {
    fn expr(&mut self, e: &Expr) {
        // Each leaf of `nodes` is a use, of which its parent says what it is.
        let leaf = match &e.kind {
            E::Local(l, _) => Some(Node::Local(self.f, *l)),
            E::Global(d) => Some(Node::Global(*d)),
            E::Closure(d) | E::FnRef(d, _) => Some(Node::Fun(*d)),
            E::AdtLit { .. } if self.wanted.contains(&e.span) => Some(Node::Lit(e.span)),
            E::Call { callee, .. } => self.callee(callee).map(Node::Ret),
            _ => None,
        };
        if let Some(n) = leaf {
            self.uses.entry(n).or_default().0 += 1;
        }
        match &e.kind {
            E::Field { base, .. } if !self.spreads.contains(&base.span) => self.fine(base),
            E::Unary {
                op: UnOp::Not,
                expr: x,
            } => self.fine(x),
            E::If { cond, .. } => self.fine(cond),
            E::Binary {
                op: BinOp::Eq | BinOp::NotEq,
                lhs,
                rhs,
            } if null(lhs) || null(rhs) => {
                self.fine(lhs);
                self.fine(rhs);
            }
            E::Match { scrutinee, arms } => {
                let mut whole = vec![];
                arms.iter().for_each(|a| bound(&a.pat, &mut whole));
                self.fine(scrutinee);
                let mut from = vec![];
                self.nodes(scrutinee, &mut from);
                for n in from {
                    let to = whole.iter().map(|l| Node::Local(self.f, *l));
                    self.to.entry(n).or_default().extend(to);
                }
            }
            E::Call {
                callee:
                    Callee::Intrinsic(
                        Intrinsic::IsNull
                        | Intrinsic::IsNullish
                        | Intrinsic::Truthy
                        | Intrinsic::Same,
                    ),
                args,
            } => args.iter().for_each(|a| self.fine(a)),
            E::Call { callee, args } => {
                if let Some(d) = self.callee(callee) {
                    if let Callee::Indirect(c) = callee {
                        self.fine(c);
                    }
                    self.given(d, args, 0);
                }
            }
            // The constructor's first parameter is the new object.
            E::New { def, args, .. } => {
                if let Some(d) = self.cx.adt(*def).and_then(|a| a.ctor) {
                    self.given(d, args, 1);
                }
            }
            E::Closure(c) => {
                for x in fn_def(self.cx, *c).into_iter().flat_map(|f| &f.captures) {
                    let to = self.to.entry(Node::Local(self.f, x.outer)).or_default();
                    to.push(Node::Local(*c, x.inner));
                }
            }
            _ => {}
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Expr(x) => self.fine(x),
            S::If { cond, .. } | S::While { cond, .. } => self.fine(cond),
            S::Let {
                local,
                init: Some(x),
            } => self.goes(x, Node::Local(self.f, *local)),
            S::LetPat { pat, init } if matches!(pat.kind, PatKind::Adt { .. }) => self.fine(init),
            S::Return(Some(x)) => self.returned(x),
            _ => {}
        }
    }
}

/// Notes the variables that are functions, those assigned to, and what function a closure is in.
struct Functions<'a, 'b>(&'a mut Flow<'b>);

impl Visit for Functions<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.0.assigned.insert((self.0.f, l));
                }
            }
            E::Closure(d) => {
                self.0.outer.insert(*d, self.0.f);
            }
            _ => {}
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(x),
        } = &s.kind
        {
            if let E::Closure(d) | E::FnRef(d, _) = &x.kind {
                self.0.functions.insert((self.0.f, *local), *d);
            }
        }
    }
}

/// Is `e` `null` or `undefined`?
fn null(e: &Expr) -> bool {
    matches!(&e.kind, E::Lit(crate::hir::Lit::Null))
}

/// The variables `p` binds to the whole of what it matches, or of a member of the union it is.
fn bound(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Some(p) => bound(p, out),
        PatKind::Variant { args, .. } | PatKind::Or(args) => {
            args.iter().for_each(|p| bound(p, out))
        }
        _ => {}
    }
}
