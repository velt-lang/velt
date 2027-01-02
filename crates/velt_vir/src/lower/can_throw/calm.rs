//! The functions that throw nothing whatever else the program has: which find no `throw`, make no
//! function a value and no promise, read nothing of an `any`, and call such functions alone. They are
//! most of a small program's: nearly all of std that it loads. Of these nothing has to be solved
//! (`solve.rs` leaves them out), and a program that asks about them alone isn't solved at all
//! (`Cx::calm_fn`).
//!
//! The reading here is short and says "no" of whatever it doesn't know: what may throw is
//! `scan.rs`'s to say. It holds in a program without proxies and views, whose reads run no code. A
//! compiler with its checks on solves the program with and without it, and compares (`ask.rs`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_sema::hir::{
    Arm, Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, Lit, Mentions, Pat,
    PatKind, Program, StmtKind as S, TyId, TyKind,
};

use super::super::any_eq::nothing_lit;
use super::super::any_proxy::PRELUDE_PROXY;
use super::super::array_view_ops::STABLE_SORT;
use super::promises::{dynamic, makes_promise, Walked};
use super::scan::quiet;
use super::settlers::{keeps, reject_param, Makers};
use super::solve::{quiet_call, slot_class, Node};
use super::{is_generator, may_throw, texts};

/// What is known of a function's body, or of the first values of a class's fields or a constant's.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Unread,
    /// It may throw, or has something only a full reading tells.
    Loud,
    /// It throws where one of these does: a range of [`Calm::runs`].
    Read(u32, u32),
    /// It throws nothing, nor does what it runs.
    Quiet,
}

/// The functions known to throw nothing, found as they are asked about.
pub(in crate::lower) struct Calm {
    of: Vec<State>,
    /// What the bodies read run, one after another.
    runs: Vec<Node>,
    reader: Reader,
    tables: Option<Tables>,
    /// The last definition that wasn't.
    pub(super) loud: Option<DefId>,
    /// What was answered by this alone, before the program was solved.
    pub(super) said: FxHashSet<Node>,
}

/// The methods in the program's tables. All that one slot may hold have one answer.
#[derive(Default)]
struct Tables {
    slots: FxHashMap<(DefId, u32), Vec<DefId>>,
    of: FxHashMap<DefId, Vec<(DefId, u32)>>,
    /// The generated functions, of which each instance has its own answer (generated.rs).
    generated: FxHashSet<DefId>,
}

impl Tables {
    fn of(p: &Program) -> Tables {
        let mut out = Tables::default();
        for (i, def) in p.defs.iter().enumerate() {
            let Def::Adt(a) = def else { continue };
            for (s, &m) in a.vtable.iter().enumerate() {
                let s = s as u32;
                out.add(p, (slot_class(p, DefId(i as u32), s), s), m);
            }
        }
        for imp in &p.impls {
            for (s, &m) in imp.methods.iter().enumerate() {
                out.add(p, (imp.iface, s as u32), m);
            }
        }
        out.generated = p.generated.keys().map(|(d, _)| *d).collect();
        out
    }

    fn add(&mut self, p: &Program, slot: (DefId, u32), m: DefId) {
        let its = self.slots.entry(slot).or_default();
        if quiet_call(p, m) || its.contains(&m) {
            return;
        }
        its.push(m);
        self.of.entry(m).or_default().push(slot);
    }
}

impl Calm {
    /// For `p`, or `None` where a read may run code of the program. The functions `missed` throw,
    /// whatever is found in them.
    pub(super) fn new<'m>(
        p: &Program,
        missed: impl IntoIterator<Item = &'m DefId>,
    ) -> Option<Calm> {
        let proxy = |d: &Def| matches!(d, Def::Adt(a) if !a.absent && a.name == PRELUDE_PROXY);
        let views = !p.object_views.pairs.is_empty() || !p.object_views.tested.is_empty();
        if p.types.one_error.is_none() || p.proxy_field_errors || views || p.defs.iter().any(proxy)
        {
            return None;
        }
        let mut of = vec![State::Unread; p.defs.len()];
        for d in missed {
            of[d.0 as usize] = State::Loud;
        }
        Some(Calm {
            of,
            runs: vec![],
            reader: Reader {
                sites: Sites::of(p),
                kinds: FxHashMap::default(),
                makers: Makers::of(p),
            },
            tables: None,
            loud: None,
            said: FxHashSet::default(),
        })
    }

    fn read(&mut self, p: &Program, d: DefId) -> State {
        let known = self.of[d.0 as usize];
        if known != State::Unread {
            return known;
        }
        let from = self.runs.len();
        let mut body = Body {
            p,
            reader: &mut self.reader,
            runs: &mut self.runs,
        };
        let state = match body.definition(d) {
            true => State::Read(from as u32, self.runs.len() as u32),
            false => {
                self.runs.truncate(from);
                State::Loud
            }
        };
        self.of[d.0 as usize] = state;
        state
    }

    /// Does `of`, a function, a class's fields or a slot, throw nothing, whatever the program does?
    pub(super) fn quiet(&mut self, p: &Program, of: Node) -> bool {
        if let Node::Fn(d) | Node::Inits(d) = of {
            match self.of[d.0 as usize] {
                State::Quiet => return true,
                State::Loud => {
                    self.loud = Some(d);
                    return false;
                }
                _ => {}
            }
        }
        let tables = self.tables.take().unwrap_or_else(|| Tables::of(p));
        let mut seen: FxHashSet<Node> = FxHashSet::from_iter([of]);
        let mut open = vec![of];
        let mut all = true;
        while let Some(n) = open.pop() {
            let mut runs = |n: Node| {
                if seen.insert(n) {
                    open.push(n);
                }
            };
            let d = match n {
                Node::Slot(c, s) => {
                    let its = tables.slots.get(&(c, s));
                    its.into_iter().flatten().for_each(|&m| runs(Node::Fn(m)));
                    continue;
                }
                Node::Fn(d) | Node::Inits(d) => d,
                _ => {
                    all = false;
                    break;
                }
            };
            let state = match tables.generated.contains(&d) {
                true => State::Loud,
                false => self.read(p, d),
            };
            match state {
                State::Quiet => {}
                State::Read(from, to) => {
                    for &r in &self.runs[from as usize..to as usize] {
                        runs(r);
                    }
                    for &(c, s) in tables.of.get(&d).into_iter().flatten() {
                        runs(Node::Slot(c, s));
                    }
                }
                State::Loud | State::Unread => {
                    self.loud = Some(d);
                    all = false;
                    break;
                }
            }
        }
        self.tables = Some(tables);
        // (Where it isn't, only of the one asked about.)
        let found = if all { State::Quiet } else { State::Loud };
        let of = if all {
            seen
        } else {
            FxHashSet::from_iter([of])
        };
        for n in of {
            if let Node::Fn(d) | Node::Inits(d) = n {
                self.of[d.0 as usize] = found;
            }
        }
        all
    }

    /// Reads all of `p`, and says of each definition whether it is quiet.
    pub(super) fn all(&mut self, p: &Program) -> Vec<bool> {
        let n = p.defs.len();
        let tables = self.tables.take().unwrap_or_else(|| Tables::of(p));
        for &d in &tables.generated {
            self.of[d.0 as usize] = State::Loud;
        }
        // The slots are numbered after the definitions.
        let slots: FxHashMap<(DefId, u32), u32> = (tables.slots.keys().zip(n as u32..))
            .map(|(&k, i)| (k, i))
            .collect();
        let mut loud = vec![false; n + slots.len()];
        let mut open: Vec<u32> = vec![];
        // Who runs what: `(what, who)`.
        let mut run_by: Vec<(u32, u32)> = vec![];
        let number = |r: Node| match r {
            Node::Fn(d) | Node::Inits(d) => Some(d.0),
            Node::Slot(c, s) => slots.get(&(c, s)).copied(),
            _ => None,
        };
        for i in 0..n as u32 {
            match self.read(p, DefId(i)) {
                State::Loud | State::Unread => {
                    loud[i as usize] = true;
                    open.push(i);
                }
                State::Read(from, to) => {
                    let its = self.runs[from as usize..to as usize].iter();
                    run_by.extend(its.filter_map(|&r| Some((number(r)?, i))));
                }
                State::Quiet => {}
            }
        }
        for (k, its) in &tables.slots {
            let s = slots[k];
            run_by.extend(its.iter().flat_map(|m| [(m.0, s), (s, m.0)]));
        }
        self.tables = Some(tables);
        run_by.sort_unstable();
        while let Some(i) = open.pop() {
            let from = run_by.partition_point(|&(what, _)| what < i);
            for &(_, who) in run_by[from..].iter().take_while(|&&(what, _)| what == i) {
                if !std::mem::replace(&mut loud[who as usize], true) {
                    open.push(who);
                }
            }
        }
        loud.truncate(n);
        loud.iter().map(|l| !l).collect()
    }
}

/// The places velt_sema marks as ones that may throw (`Program::throwing_ops`), of which most are none:
/// a bit by a place's hash says so first.
struct Sites {
    bits: Vec<u64>,
}

impl Sites {
    fn of(p: &Program) -> Sites {
        let words = (p.throwing_ops.len() / 8).next_power_of_two().max(16);
        let mut out = Sites {
            bits: vec![0; words],
        };
        for &s in &p.throwing_ops {
            let (w, b) = out.at(s);
            out.bits[w] |= 1 << b;
        }
        out
    }

    fn at(&self, s: Span) -> (usize, u32) {
        let h = (s.lo ^ s.file.0.rotate_left(17)).wrapping_mul(0x9e37_79b1);
        ((h >> 6) as usize & (self.bits.len() - 1), h & 63)
    }

    fn has(&self, p: &Program, s: Span) -> bool {
        let (w, b) = self.at(s);
        self.bits[w] >> b & 1 != 0 && p.throwing_ops.contains(&s)
    }
}

/// What a type is, for the reading: a bit each.
type Kind = u8;
/// A function type or a generator's that may throw.
const CALLED: Kind = 1;
/// One of the types a value of any type may have.
const ANY: Kind = 2;
/// A value of it may hold a promise.
const PROMISE: Kind = 4;
/// It may hold the settlers of a promise (settlers.rs).
const SETTLERS: Kind = 8;
/// Its text may be more than its own.
const TEXT: Kind = 16;

struct Reader {
    sites: Sites,
    kinds: FxHashMap<TyId, Kind>,
    makers: Makers,
}

impl Reader {
    fn kind(&mut self, p: &Program, t: TyId) -> Kind {
        match p.types.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => return 0,
            TyKind::Unit | TyKind::Never | TyKind::Literal(_) => return 0,
            _ => {}
        }
        if let Some(&k) = self.kinds.get(&t) {
            return k;
        }
        let types = &p.types;
        let own = types.may_mention(t, Mentions::PARAM);
        let text = own || texts::refused(p, types, t) || texts::by_object(p, types, t);
        let mut k = if text { TEXT } else { 0 };
        let called = match types.kind(t) {
            TyKind::FnPtr { .. } => may_throw(types, t),
            TyKind::Adt(d, _) => is_generator(p, *d),
            _ => false,
        };
        k |= if called { CALLED } else { 0 };
        k |= if dynamic(p, t) { ANY } else { 0 };
        k |= if makes_promise(p, t) { PROMISE } else { 0 };
        let mut w = Walked {
            makers: self.makers,
            ..Walked::default()
        };
        w.viewed(p, t);
        let settles = w.any || !w.values.is_empty();
        k |= if settles { SETTLERS } else { 0 };
        self.kinds.insert(t, k);
        k
    }
}

/// The reading of one body. Each function says whether all is known to throw nothing but by what is
/// in `runs`.
struct Body<'p, 'r> {
    p: &'p Program,
    reader: &'r mut Reader,
    runs: &'r mut Vec<Node>,
}

impl Body<'_, '_> {
    fn definition(&mut self, d: DefId) -> bool {
        let p = self.p;
        match p.def(d) {
            Def::Fn(f) => {
                if f.is_async || f.is_generator || f.name == STABLE_SORT || self.may_reject(f) {
                    return false;
                }
                // A constructor gives the fields their first values itself.
                if let Some(TyKind::Adt(c, _)) = f.self_ty.map(|t| p.types.kind(t)) {
                    if matches!(p.def(*c), Def::Adt(a) if a.ctor == Some(d)) {
                        self.runs.push(Node::Inits(*c));
                    }
                }
                self.block(&f.body.block)
            }
            Def::Adt(a) => super::which::firsts(a).all(|e| self.expr(e)),
            Def::Global(g) => self.expr(&g.init),
            _ => true,
        }
    }

    /// Is `f` a closure that may be given the `reject` of a promise it settles? Whether it reads that is
    /// asked of its body (settlers.rs).
    fn may_reject(&mut self, f: &FnDef) -> bool {
        let closure = f.name.ends_with('}') || !f.captures.is_empty();
        let given = || reject_param(self.p, f).map(|l| f.body.locals[l.0 as usize].ty);
        closure && given().is_some_and(|t| self.reader.kind(self.p, t) != 0)
    }

    fn marked(&self, s: Span) -> bool {
        self.reader.sites.has(self.p, s)
    }

    fn block(&mut self, b: &Block) -> bool {
        b.stmts
            .iter()
            .all(|s| !self.marked(s.span) && self.stmt(&s.kind))
            && b.value.as_ref().is_none_or(|e| self.expr(e))
    }

    fn stmt(&mut self, s: &S) -> bool {
        match s {
            S::Let { init, .. } | S::Return(init) => init.as_ref().is_none_or(|e| self.expr(e)),
            S::LetPat { pat, init } => self.apart(init.ty) && self.pattern(pat) && self.expr(init),
            S::Expr(e) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond) && self.block(then) && els.as_ref().is_none_or(|b| self.block(b))
            }
            S::While {
                cond, body, step, ..
            } => self.expr(cond) && self.block(body) && step.as_ref().is_none_or(|e| self.expr(e)),
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                self.reader.kind(self.p, iter.ty) & (CALLED | ANY) == 0
                    && self.apart(iter.ty)
                    && self.pattern(binding)
                    && self.expr(iter)
                    && self.block(body)
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body)
                    && catch.as_ref().is_none_or(|(_, b)| self.block(b))
                    && finally.as_ref().is_none_or(|b| self.block(b))
            }
            S::Break(_) | S::Continue(_) => true,
            S::Block(b) => self.block(b),
        }
    }

    /// A pattern takes a value of type `t` apart.
    fn apart(&mut self, t: TyId) -> bool {
        self.reader.kind(self.p, t) & SETTLERS == 0
    }

    fn pattern(&self, x: &Pat) -> bool {
        !self.marked(x.span)
            && match &x.kind {
                PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                    ps.iter().all(|x| self.pattern(x))
                }
                PatKind::Array { elems, .. } => elems.iter().all(|x| self.pattern(x)),
                PatKind::Adt { fields } => fields.iter().all(|(_, x)| self.pattern(x)),
                PatKind::Some(x) => self.pattern(x),
                PatKind::Wildcard
                | PatKind::Binding(..)
                | PatKind::Lit(_)
                | PatKind::None
                | PatKind::InstanceOf(_) => true,
            }
    }

    fn arm(&mut self, a: &Arm) -> bool {
        self.pattern(&a.pat) && a.guard.as_ref().is_none_or(|g| self.expr(g)) && self.expr(&a.body)
    }

    /// Seen as another type: the settlers of a promise can't be followed there.
    fn converted(&mut self, x: &Expr) -> bool {
        self.reader.kind(self.p, x.ty) & SETTLERS == 0 && self.expr(x)
    }

    fn given(&mut self, targs: &[TyId]) -> bool {
        (targs.iter()).all(|&t| self.reader.kind(self.p, t) & SETTLERS == 0)
    }

    fn exprs(&mut self, xs: &[Expr]) -> bool {
        xs.iter().all(|x| self.expr(x))
    }

    fn expr(&mut self, e: &Expr) -> bool {
        if self.marked(e.span) {
            return false;
        }
        match &e.kind {
            E::Lit(_) | E::ConstArray(_) | E::Global(_) | E::Local(..) => true,
            E::Unary { expr: x, .. }
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. } => self.expr(x),
            E::Cast(x) | E::Upcast(x) | E::Downcast(x) | E::ToDyn { expr: x, .. } => {
                self.converted(x)
            }
            E::Field { base: x, .. } => self.converted(x),
            E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => {
                self.expr(lhs) && self.expr(rhs)
            }
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.expr(place) && self.expr(value)
            }
            E::Index { base, index, .. } => self.expr(base) && self.expr(index),
            E::If { cond, then, els } => self.expr(cond) && self.expr(then) && self.expr(els),
            E::Block(b) => self.block(b),
            E::AdtLit { fields: xs, .. }
            | E::Variant { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs) => self.exprs(xs),
            E::Match { scrutinee, arms } => {
                self.apart(scrutinee.ty) && self.expr(scrutinee) && arms.iter().all(|a| self.arm(a))
            }
            E::New {
                def,
                type_args,
                args,
            } => {
                if let Def::Adt(a) = self.p.def(*def) {
                    self.runs.extend(a.ctor.map(Node::Fn));
                }
                self.runs.push(Node::Inits(*def));
                self.given(type_args) && self.exprs(args)
            }
            E::Call {
                callee: Callee::Intrinsic(I::FnAddress | I::ExportedAddress | I::CFunctionOf),
                args,
            } => self.addresses(args),
            E::Call { callee, args } => self.call(callee, args, e.ty) && self.exprs(args),
            // Functions made values, and what waits.
            E::FnRef(..) | E::Closure(_) | E::Await(_) | E::Throw(_) => false,
        }
    }

    /// The address of a function goes to code that calls it as one that throws nothing: of one that
    /// throws nothing nothing is to be said. (An exported one is told by its number: what C is given
    /// of it takes its error itself.)
    fn addresses(&mut self, args: &[Expr]) -> bool {
        args.iter().all(|a| match &a.kind {
            E::Lit(_) => true,
            E::FnRef(d, targs) if !quiet_call(self.p, *d) => {
                self.runs.push(Node::Fn(*d));
                self.given(targs)
            }
            _ => false,
        })
    }

    fn call(&mut self, callee: &Callee, args: &[Expr], ret: TyId) -> bool {
        let p = self.p;
        match callee {
            Callee::Def(d, targs) => {
                match p.def(*d) {
                    // (`join` may be of elements that have no text: `Scan::call`.)
                    Def::Fn(f) => {
                        if quiet_call(p, *d)
                            || f.name.ends_with(".join")
                            || velt_common::std_hooks::range_fault(&f.name).is_some()
                            || velt_common::std_hooks::fault_variant(&f.name).is_some()
                        {
                            return false;
                        }
                        self.runs.push(Node::Fn(*d));
                    }
                    _ if self.reader.kind(p, ret) & PROMISE != 0 => return false,
                    _ => {}
                }
                self.given(targs)
            }
            Callee::Indirect(_) => false,
            Callee::Virtual { slot } => match args.first().map(|r| p.types.kind(r.ty)) {
                Some(TyKind::Adt(d, _)) => {
                    let class = slot_class(p, *d, *slot);
                    self.runs.push(Node::Slot(class, *slot));
                    true
                }
                _ => false,
            },
            Callee::Dyn {
                slot,
                method_type_args,
                ..
            } => match args.first().map(|r| p.types.kind(r.ty)) {
                Some(TyKind::Dyn(i, _)) => {
                    self.runs.push(Node::Slot(*i, *slot));
                    self.given(method_type_args)
                }
                _ => false,
            },
            Callee::ParamMethod {
                iface,
                slot,
                method_type_args,
                ..
            } => {
                self.runs.push(Node::Slot(*iface, *slot));
                self.given(method_type_args)
            }
            Callee::Intrinsic(i) => self.intrinsic(*i, args, ret),
        }
    }

    fn intrinsic(&mut self, i: I, args: &[Expr], ret: TyId) -> bool {
        let p = self.p;
        let given = (args.iter()).fold(0, |k, a| k | self.reader.kind(p, a.ty));
        match i {
            I::ToString | I::ConcatToString | I::TemplateToString => return given == 0,
            I::Panic => {
                // (A conversion that failed is an error.)
                let fails = |s: &str| {
                    velt_sema::hir::failed_conversion(s)
                        .or(velt_sema::hir::failed_assertion(s))
                        .is_some()
                };
                return !matches!(args, [Expr { kind: E::Lit(Lit::Str(s)), .. }] if fails(s));
            }
            // A member of a recursive group made a value: itself, or another (`n.f = h` in `h`).
            I::ClosureSibling(_) => return false,
            I::Attempt | I::KeyRead | I::KeyWrite | I::AnyAccessor => return false,
            I::RecordViewGet | I::RecordViewSet | I::RecordViewDelete => return false,
            I::GeneratorEmbed | I::YieldDelegate => return false,
            // (`Scan::copies_whole`.)
            I::WholeSource | I::SpreadObject if !p.whole_copies.is_empty() => return false,
            I::AnyLooseEq | I::LooseEq if !args.iter().any(nothing_lit) => return false,
            _ => {}
        }
        let own = self.reader.kind(p, ret);
        let nothing = matches!(i, I::AnyLooseEq | I::LooseEq);
        // (What goes into memory and comes out of it may be another program's: `CanThrow::raw`.)
        let moves = matches!(i, I::SlotTake | I::SlotPut | I::SlotStore | I::SlotTransfer);
        let function = |t: TyId| matches!(p.types.kind(t), TyKind::FnPtr { .. });
        if moves && (function(ret) || args.iter().any(|a| function(a.ty))) {
            return false;
        }
        (given | own) & (PROMISE | if moves { CALLED } else { 0 }) == 0
            && (quiet(i) || nothing || given & CALLED == 0 && (given | own) & ANY == 0)
            && (keeps(i) || given & SETTLERS == 0)
    }
}
