//! Whose is a value a `read` callback names: the code's outside every read, the reader's or the
//! store's, or not known here (`cond ? mine[0] : new Box()`)?
//!
//! What changes an object of the caller's counts as the caller (as_caller.rs), what changes a
//! reader's own as a reader, and an object outside the lock set doesn't say at run time which it
//! is. So where one is changed that isn't known, readers take turns (`Boxing::reads_mixed`), and
//! nothing counts as a reader. An object of the lock set tells by its count word (`LOCAL`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, Callee, DefId, ExprKind as K, Intrinsic, LocalId, TyKind};

use crate::lower::frozen::place_root;
use crate::lower::module_state::walk_block_all;
use crate::lower::takes_out::Gives;
use crate::lower::{takes_out, unset_reads, FnLower, LkMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lower) enum Whose {
    /// Of the code outside every read.
    Callers,
    /// The reader's own, or the store's.
    Readers,
    /// The caller's or not, by what the program does.
    Either,
    /// Not told by what the callback says, and nothing in it speaks for the caller's.
    Unknown,
}

impl Whose {
    /// May it be the caller's, by what the callback says?
    fn may_be_callers(self) -> bool {
        matches!(self, Whose::Callers | Whose::Either)
    }

    /// As one that isn't wholly so any more.
    fn unsure(self) -> Whose {
        match self.may_be_callers() {
            true => Whose::Either,
            false => Whose::Unknown,
        }
    }
}

/// Of one of two values. `None`: a value that holds nothing (`null`).
fn either(a: Option<Whose>, b: Option<Whose>) -> Option<Whose> {
    match (a, b) {
        (Some(a), Some(b)) if a != b => Some(match a.may_be_callers() || b.may_be_callers() {
            true => Whose::Either,
            false => Whose::Unknown,
        }),
        (a, b) => a.or(b),
    }
}

/// Is the function `name` std's, or one its generators wrote for a program?
fn of_std(name: &str) -> bool {
    (name.strip_prefix("<generated>/").unwrap_or(name)).starts_with("std/")
}

/// How many variables and expressions of a value are looked through.
const STEPS: u32 = 64;

/// What was asked on the way to an answer.
#[derive(Default)]
struct Asked {
    /// The variables being asked of, each with which question, the outermost first.
    open: Vec<(LocalId, AskedOf)>,
    /// Those answered, each with the first of `open` it left out as that was being asked already: an
    /// answer that holds until that one has its own.
    known: FxHashMap<(LocalId, AskedOf), (Option<Whose>, usize)>,
    /// The first of `open` left out since the innermost was opened.
    left_out: Option<usize>,
    /// Was one left out at all? It says nothing of itself.
    again: bool,
    steps: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AskedOf {
    Itself,
    Part,
    /// What was put into it (`whose_put`).
    Put,
}

impl FnLower<'_, '_> {
    /// Whose is the value of `e`, in a `read` callback's code that knows its captures?
    pub(in crate::lower) fn whose(&mut self, e: &hir::Expr) -> Whose {
        if !self.own_captures {
            return Whose::Readers;
        }
        let mut asked = Asked::default();
        let found = self.whose_at(e, false, &mut asked);
        // (Given nothing but itself: no value says whose it is.)
        found.unwrap_or(match asked.again {
            false => Whose::Readers,
            true => Whose::Unknown,
        })
    }

    /// Is `e` an object outside the lock set that the callback can't tell whose it is?
    pub(in crate::lower) fn unknown_outside(&mut self, e: &hir::Expr) -> bool {
        let t = self.sub(e.ty);
        self.own_captures
            && self.untold(t)
            && matches!(self.whose(e), Whose::Unknown | Whose::Either)
    }

    /// Would a reader that changes `e`, an object of type `ty`, change what is the caller's: free too early what it
    /// points at, where it doesn't say whose it is, or stop the program, where it does?
    fn takes_turns(&mut self, e: &hir::Expr, ty: hir::TyId) -> bool {
        match self.whose(e) {
            Whose::Callers | Whose::Either => {
                self.cx.reaches_lock_set(ty) || self.cx.is_dynamic(ty)
            }
            Whose::Unknown => self.untold(ty),
            Whose::Readers => false,
        }
    }

    /// Is `e` an object of the lock set, found by no variable of the caller's itself (`m.get(k)!`), that may
    /// be the caller's? A reader that changes it stops the program.
    pub(in crate::lower) fn stops_at(&mut self, e: &hir::Expr) -> bool {
        let t = self.sub(e.ty);
        self.own_captures
            && self.mode == LkMode::Read
            && self.lock_ref(t).is_some()
            && !self.captured_root(e)
            && self.whose(e).may_be_callers()
    }

    /// Is `e` a part of whichever member of a union has it (`u.all`): read in a `match`, and no place of the
    /// caller's? (`x!` is a `match` that gives what it looks at.)
    pub(in crate::lower) fn of_member(&mut self, e: &hir::Expr) -> bool {
        let K::Match { arms, .. } = &unset_reads::unshared(e).kind else {
            return false;
        };
        arms.iter().any(|a| {
            let t = self.sub(a.body.ty);
            !self.cx.is_never(t) && !matches!(unset_reads::unshared(&a.body).kind, K::Local(..))
        })
    }

    /// Code that isn't the callback's changes `a` or something in it: may that be the caller's, and not all of
    /// `a` is (a new object that holds one)?
    pub(in crate::lower) fn changed_mixes(&mut self, a: &hir::Expr) -> bool {
        let t = self.sub(a.ty);
        if !self.own_captures || self.mode != LkMode::Read || self.captured_root(a) {
            return false;
        }
        if self.callers_value(a) {
            return self.lock_ref(t).is_some();
        }
        let of = self.whose_any(std::slice::from_ref(a), &mut Asked::default());
        of.is_some_and(|w| w.may_be_callers() || w == Whose::Unknown && self.untold(t))
    }

    /// May a value of type `ty` be an object that doesn't tell at run time who made it?
    pub(in crate::lower) fn untold(&mut self, ty: hir::TyId) -> bool {
        (self.cx.reaches_lock_set(ty) || self.cx.is_dynamic(ty)) && self.lock_ref(ty).is_none()
    }

    /// `part`: of what is read from it, which a new object of the reader's may have from either.
    fn whose_at(&mut self, e: &hir::Expr, part: bool, asked: &mut Asked) -> Option<Whose> {
        let t = self.sub(e.ty);
        if !self.cx.reaches_lock_set(t) && !self.cx.is_dynamic(t) {
            return None;
        }
        asked.steps += 1;
        if asked.steps > STEPS {
            return Some(Whose::Unknown);
        }
        // A copy of an object type's fields is a new object.
        if self.part_copy_upcast(e) {
            return Some(Whose::Readers);
        }
        if self.captured_root(e) {
            return Some(Whose::Callers);
        }
        match &e.kind {
            K::Lit(_) | K::ConstArray(_) | K::Throw(_) => None,
            K::Local(l, _) => self.whose_local(*l, part, asked),
            K::Field { base, .. } | K::Index { base, .. } => self.whose_at(base, true, asked),
            K::WrapSome(x)
            | K::UnwrapSome(x, _)
            | K::UnwrapVariant { expr: x, .. }
            | K::Upcast(x)
            | K::Downcast(x)
            | K::Cast(x)
            | K::Await(x)
            | K::ToDyn { expr: x, .. } => self.whose_at(x, part, asked),
            K::Assign { value, .. } => self.whose_at(value, part, asked),
            K::If { then, els, .. } => {
                let then = self.whose_at(then, part, asked);
                either(then, self.whose_at(els, part, asked))
            }
            K::Logical { lhs, rhs, .. } => {
                let lhs = self.whose_at(lhs, part, asked);
                either(lhs, self.whose_at(rhs, part, asked))
            }
            K::Block(b) => match &b.value {
                Some(v) => self.whose_at(v, part, asked),
                None => None,
            },
            K::Match { arms, .. } => arms
                .iter()
                .fold(None, |w, a| either(w, self.whose_at(&a.body, part, asked))),
            // A new object is the reader's; what it was made of stays whose it was.
            K::New { args: xs, .. } if part => {
                let of = self.whose_any(xs, asked);
                of.map(|w| if w == Whose::Readers { w } else { w.unsure() })
            }
            K::AdtLit { fields: xs, .. }
            | K::Variant { args: xs, .. }
            | K::ArrayLit(xs)
            | K::Tuple(xs)
                if part =>
            {
                self.whose_any(xs, asked)
            }
            K::New { .. } | K::AdtLit { .. } | K::Variant { .. } | K::ArrayLit(_) | K::Tuple(_) => {
                Some(Whose::Readers)
            }
            // Called, it may give what it captured.
            K::Closure(d) if part => self.whose_captured(*d, asked),
            K::Closure(_) | K::FnRef(..) => Some(Whose::Readers),
            K::Call { callee, args } => self.whose_result(callee, args, part, asked),
            _ => Some(Whose::Unknown),
        }
    }

    /// Of what closure `def` captured: the reader's, or not known.
    fn whose_captured(&mut self, def: DefId, asked: &mut Asked) -> Option<Whose> {
        let f = self.cx.fn_def(def);
        let mut all = Some(Whose::Readers);
        for c in &f.captures {
            let e = self.variable(c.outer);
            all = either(all, self.whose_at(&e, true, asked));
        }
        all
    }

    /// The variable `l` of this function, as an expression.
    fn variable(&self, l: LocalId) -> hir::Expr {
        hir::Expr {
            kind: K::Local(l, hir::UseMode::Borrow),
            ty: self.info[l.0 as usize].ty,
            span: velt_common::Span::default(),
        }
    }

    /// Is the argument `a` a reader's function that gives what the lock set may hold, or an object
    /// made here that holds one? Code that runs for the caller would let go of what such a function
    /// gives, which the reader didn't count.
    pub(in crate::lower) fn lends_function(&mut self, a: &hir::Expr) -> bool {
        match &takes_out::strip(a).kind {
            K::Closure(d) => {
                let t = self.sub(self.cx.fn_def(*d).ret);
                self.cx.reaches_lock_set(t) || self.cx.is_dynamic(t)
            }
            K::New { args: xs, .. }
            | K::AdtLit { fields: xs, .. }
            | K::Variant { args: xs, .. }
            | K::ArrayLit(xs)
            | K::Tuple(xs) => xs.iter().any(|x| self.lends_function(x)),
            K::WrapSome(x) | K::ToDyn { expr: x, .. } => self.lends_function(x),
            _ => false,
        }
    }

    /// May code of a `read` callback that captured closure `def`'s variables run a trap of a `Proxy` of
    /// the caller's around what the lock set may hold? The handler is the caller's code, and no call
    /// of it is seen here.
    pub(in crate::lower) fn captures_proxy(&mut self, def: DefId) -> bool {
        if !self.cx.has_proxies() {
            return false;
        }
        let f = self.cx.fn_def(def);
        let mut work: Vec<_> = (f.captures.iter())
            .map(|c| self.info[c.outer.0 as usize].ty)
            .collect();
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            let t = self.sub(t);
            let t = self.cx.ph_rep(t);
            if !seen.insert(t) || self.cx.is_ph(t) {
                continue;
            }
            if self.cx.proxiable(t) && self.cx.reaches_lock_set(t) {
                return true;
            }
            match self.cx.kind(t) {
                TyKind::Str | TyKind::Dyn(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) => {}
                TyKind::Shared(_) | TyKind::Promise(..) => {}
                TyKind::Array(e) | TyKind::Option(e, _) => work.push(e),
                _ => work.extend(self.cx.part_types(t)),
            }
        }
        false
    }

    /// Of any of `xs` or of what is in them, at any depth.
    fn whose_any(&mut self, xs: &[hir::Expr], asked: &mut Asked) -> Option<Whose> {
        let mut all = None;
        for x in xs {
            if !self.gives_none_of_value(x) {
                all = either(all, self.whose_at(x, false, asked));
                all = either(all, self.whose_at(x, true, asked));
            }
        }
        all
    }

    /// Of what a call of `callee` with `args` gives back: the caller's only where that is proved. A
    /// function may give back a new object, or one of what it was given, and nothing says so later.
    fn whose_result(
        &mut self,
        callee: &Callee,
        args: &[hir::Expr],
        part: bool,
        asked: &mut Asked,
    ) -> Option<Whose> {
        let given = self.whose_any(args, asked);
        let gives = match callee {
            Callee::Def(d, _) => self.cx.gives(*d),
            Callee::Intrinsic(Intrinsic::ArrayPop | Intrinsic::ArrayTake) => Gives::Element,
            // The same value, named once more.
            Callee::Intrinsic(Intrinsic::Share) => {
                return self.whose_at(args.first()?, part, asked)
            }
            Callee::Intrinsic(Intrinsic::Clone) => return Some(Whose::Readers),
            _ => Gives::Unknown,
        };
        let proved = match gives {
            Gives::Element => self.whose_at(args.first()?, true, asked),
            Gives::Elements if part => given,
            Gives::Elements => Some(Whose::Readers),
            // (Its own function may give another.)
            Gives::Parameter if !args.iter().any(|a| self.lends_function(a)) => given,
            _ => None,
        };
        if proved.is_some() {
            return proved;
        }
        let through = match callee {
            Callee::Indirect(f) => self.whose_at(f, true, asked),
            _ => None,
        };
        Some(match either(through, given) {
            Some(Whose::Readers) | None => Whose::Readers,
            Some(w) => w.unsure(),
        })
    }

    /// Of a variable that isn't the caller's as a whole: of each value it is given.
    fn whose_local(&mut self, l: LocalId, part: bool, asked: &mut Asked) -> Option<Whose> {
        let of = if part { AskedOf::Part } else { AskedOf::Itself };
        self.once((l, of), asked, |lw, asked| lw.whose_given(l, part, asked))
    }

    /// What `f` says of `of`, asked once. `None` where the question is being asked already.
    fn once(
        &mut self,
        of: (LocalId, AskedOf),
        asked: &mut Asked,
        f: impl FnOnce(&mut Self, &mut Asked) -> Option<Whose>,
    ) -> Option<Whose> {
        let first = |a: Option<usize>, b: usize| Some(a.map_or(b, |a| a.min(b)));
        if let Some(&(w, out)) = asked.known.get(&of) {
            if out < asked.open.len() {
                asked.left_out = first(asked.left_out, out);
            }
            return w;
        }
        if let Some(at) = asked.open.iter().position(|o| *o == of) {
            asked.again = true;
            asked.left_out = first(asked.left_out, at);
            return None;
        }
        let (at, outer) = (asked.open.len(), asked.left_out.take());
        asked.open.push(of);
        let w = f(self, asked);
        asked.open.pop();
        // What left this one out is asked again with its answer known.
        asked.known.retain(|_, (_, out)| *out != at);
        let out = asked.left_out.filter(|&o| o < at);
        asked.known.insert(of, (w, out.unwrap_or(usize::MAX)));
        asked.left_out = match (out, outer) {
            (Some(o), _) => first(outer, o),
            _ => outer,
        };
        w
    }

    fn whose_given(&mut self, l: LocalId, part: bool, asked: &mut Asked) -> Option<Whose> {
        let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) else {
            return Some(Whose::Unknown);
        };
        // The store, and what a reader gives a closure of its own (`gives` asks that).
        if f.params.iter().any(|p| p.local == l) {
            return Some(Whose::Readers);
        }
        let (given, in_closure) = self.values_given(l);
        // (What a `catch` binds, or any binding not listed there.)
        let untraced = in_closure || given.is_empty();
        let mut all = untraced.then_some(Whose::Unknown);
        for (e, of_part) in given {
            all = either(all, self.whose_at(e, part || of_part, asked));
        }
        // What was put into it since (`xs.push(mine[0])`).
        if part && self.body_changes_part(l) {
            let put = self.whose_put(l, asked);
            return Some(match either(all, put) {
                Some(w) if w != Whose::Readers => w.unsure(),
                _ => Whose::Readers,
            });
        }
        all
    }

    /// Of what the callback may have put into what its variable `l` holds: what it assigns to a part of it,
    /// what it gives a call beside it, and the same of each variable that names a part of it. Not known
    /// where it is in another object, or a closure has it that isn't given to a call right there.
    fn whose_put(&mut self, l: LocalId, asked: &mut Asked) -> Option<Whose> {
        self.once((l, AskedOf::Put), asked, |lw, asked| lw.put_into(l, asked))
    }

    fn put_into(&mut self, l: LocalId, asked: &mut Asked) -> Option<Whose> {
        let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) else {
            return Some(Whose::Unknown);
        };
        let of_l = |e: &hir::Expr| place_root(takes_out::strip(e)) == Some(l);
        let hir = self.cx.hir;
        let has_l = |d: DefId| match hir.def(d) {
            hir::Def::Fn(f) => f.captures.iter().any(|c| c.outer == l),
            _ => false,
        };
        let (mut put, mut lent, mut kept, mut named) = (vec![], vec![], vec![], false);
        walk_block_all(&f.body.block, &mut |e| match &e.kind {
            K::Assign { place, value } if !matches!(place.kind, K::Local(..)) && of_l(place) => {
                put.push((**value).clone());
            }
            K::Call { args, .. } => {
                let closure = |a: &hir::Expr| match a.kind {
                    K::Closure(d) if has_l(d) => Some(d),
                    _ => None,
                };
                let lends: Vec<DefId> = args.iter().filter_map(closure).collect();
                if !lends.is_empty() || args.iter().any(of_l) {
                    let beside = args.iter().filter(|a| !of_l(a) && closure(a).is_none());
                    put.extend(beside.cloned());
                }
                lent.extend(lends);
            }
            K::Closure(d) if has_l(*d) => kept.push(*d),
            K::AdtLit { fields: xs, .. }
            | K::New { args: xs, .. }
            | K::Variant { args: xs, .. }
            | K::ArrayLit(xs)
            | K::Tuple(xs) => named |= xs.iter().any(of_l),
            _ => {}
        });
        if named || kept.iter().any(|d| !lent.contains(d)) {
            return Some(Whose::Unknown);
        }
        let mut all = self.whose_any(&put, asked);
        for d in lent {
            for c in &self.cx.fn_def(d).captures {
                if c.outer != l {
                    let e = self.variable(c.outer);
                    all = either(all, self.whose_any(&[e], asked));
                }
            }
        }
        for v in self.aliases_of(l) {
            all = either(all, self.whose_put(v, asked));
        }
        all
    }

    /// A closure the callback makes: does it change an object outside the lock set that it has
    /// from a variable of the callback's, and that may be the caller's? (The closure's own code
    /// takes such a variable for a reader's.)
    pub(in crate::lower) fn closure_mixes(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        let mut own = vec![];
        for c in &f.captures {
            let e = self.variable(c.outer);
            let t = self.sub(e.ty);
            let captured = match self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                Some(hir::Def::Fn(f)) => f.captures.iter().any(|o| o.inner == c.outer),
                _ => true,
            };
            if !captured && (self.takes_turns(&e, t) || self.changed_mixes(&e)) {
                own.push(c.outer);
            }
        }
        !own.is_empty() && (self.variables_changed(def).iter()).any(|l| own.contains(l))
    }

    /// Notes that readers take turns where a call of `def` changes an object outside the lock set among `args` that isn't known to be
    /// the caller's or the reader's. `before`: the arguments before them;
    /// `ret`: what it returns.
    pub(in crate::lower) fn note_unknown(
        &mut self,
        def: DefId,
        args: &[hir::Expr],
        (before, ret): (usize, hir::TyId),
    ) {
        // std calls it (`JSON.stringify` an object's `toJSON`).
        if let (Some(o), 0) = (args.first(), before) {
            let by_std = self
                .cx
                .cur_def
                .is_some_and(|d| of_std(&self.cx.fn_def(d).name));
            let f = self.cx.fn_def(def);
            if by_std && f.self_ty.is_some() && !of_std(&f.name) {
                let class = self.sub(o.ty);
                self.note_hook(def, class);
            }
        }
        if !self.own_captures || self.mode != LkMode::Read {
            return;
        }
        // A generator's code runs later, in steps, and the reader lets go of what it holds.
        let ret = match self.cx.kind(ret) {
            TyKind::Option(e, _) => e,
            _ => ret,
        };
        let steps = self.cx.fn_def(def).is_generator || self.cx.is_generator_obj(ret);
        let lends = args.iter().any(|a| self.lends_function(a));
        // A container of std changes what it holds itself, not what is in that.
        let deep = !self.cx.fn_def(def).name.starts_with("std/");
        let changes = (args.iter().enumerate()).any(|(i, a)| {
            if !self.cx.changes_arg(def, (before + i) as u32) {
                return false;
            }
            let t = self.sub(a.ty);
            match steps || lends {
                true if self.untold(t) && self.whose(a) != Whose::Readers => true,
                // (A new object that holds the caller's: `for (const x of new S(mine))`.)
                _ if deep && steps => self.changed_mixes(a),
                true => false,
                _ if deep => self.changed_mixes(a),
                _ => self.unknown_outside(a) || self.stops_at(a),
            }
        });
        if changes {
            self.cx.facts.reads_mixed.set();
        }
    }

    /// Notes that readers take turns where the constructor of `class`, given `args`, changes what may be the
    /// caller's among them. It counts as the reader, whose the new object is.
    pub(in crate::lower) fn note_made(&mut self, class: DefId, args: &[hir::Expr]) {
        if !self.own_captures || self.mode != LkMode::Read {
            return;
        }
        let changes = (args.iter().enumerate()).any(|(i, a)| {
            let t = self.sub(a.ty);
            let of = self.whose_any(std::slice::from_ref(a), &mut Asked::default());
            of.is_some_and(|w| w.may_be_callers() || w == Whose::Unknown && self.untold(t))
                && self.cx.ctor_changes(class, i)
        });
        if changes {
            self.cx.facts.reads_mixed.set();
        }
    }

    /// Notes that readers take turns where hook method `m` (`toJSON`, `toString`), which changes its object of type
    /// `cls` or what that holds, may be called in a read: nothing there says whose the object is.
    pub(in crate::lower) fn note_hook(&mut self, m: DefId, cls: hir::TyId) {
        let reads = matches!(self.mode, LkMode::Read | LkMode::Checked);
        let own = !of_std(&self.cx.fn_def(m).name);
        if reads && own && self.cx.reaches_lock_set(cls) && self.cx.changes_arg(m, 0) {
            self.cx.facts.reads_mixed.set();
        }
    }

    /// May a call by name of `def` change its argument `i`, passed as `mode`? A method may change its
    /// receiver. One lent may be changed too: sema says so of a function that is also used as a value.
    pub(in crate::lower) fn may_change(
        &mut self,
        def: DefId,
        i: usize,
        mode: hir::PassMode,
    ) -> bool {
        match mode {
            _ if i == 0 && self.cx.fn_def(def).self_ty.is_some() => true,
            hir::PassMode::BorrowMut => true,
            hir::PassMode::Borrow => self.cx.changes_arg(def, i as u32),
            hir::PassMode::Owned | hir::PassMode::Copy => false,
        }
    }

    /// Does the call by name of `def` with `args` (by `modes`), which may change what is the caller's among
    /// them, run by the caller's counts, its result of type `ret` handed to the reader? It counts
    /// whatever it is given so: where that may be the store's too, which other readers are at, or the
    /// result can't be handed, readers take turns. A container of std's only looks at what it is lent.
    pub(in crate::lower) fn runs_for_caller(
        &mut self,
        def: DefId,
        ret: hir::TyId,
        args: &[hir::Expr],
        modes: &[hir::PassMode],
    ) -> bool {
        let handed = self.hand_result_ok(ret, args, modes);
        if self.mode != LkMode::Read || self.cx.fn_def(def).name.starts_with("std/") {
            return handed;
        }
        let mixes = (args.iter().enumerate()).any(|(i, a)| match self.callers_value(a) {
            // The caller's own, which it changes, where the result leaves the call to the reader.
            true => !handed && self.cx.changes_arg(def, i as u32),
            false => !self.gives_none_of_value(a) && !self.new_for_call(a),
        });
        if mixes {
            self.cx.facts.reads_mixed.set();
        }
        handed
    }

    /// Whose are `args`, of a `read` callback's call with a closure among them, which is given them
    /// or a part of them? `None`: a reader's, or there is no closure.
    pub(in crate::lower) fn gives(&mut self, args: &[hir::Expr]) -> Option<Whose> {
        if self.mode != LkMode::Read
            || !self.own_captures
            || !args.iter().any(|a| matches!(a.kind, K::Closure(_)))
        {
            return None;
        }
        let mut all = None;
        for a in args.iter().filter(|a| !matches!(a.kind, K::Closure(_))) {
            let of = self.whose_any(std::slice::from_ref(a), &mut Asked::default());
            all = either(all, of);
        }
        all.filter(|&w| w != Whose::Readers)
    }
}
