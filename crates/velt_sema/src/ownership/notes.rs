//! A trial, not for a release (#7066): the pass modes from one record per function (`Note`),
//! made once from its body, and a sum over the records. `VELT_NOTES=<file>`: beside
//! `infer_modes`, with the differences appended to the file.

use rustc_hash::{FxHashMap, FxHashSet};
use std::time::Instant;

use super::derived;
use super::evidence::{self, in_root_memory, is_whole};
use super::fn_values::{holds_fn, is_fn, made_of};
use super::infer::{current_mode, through_class, with_body};
use super::kept_fns;
use super::patch::{self, call_target, Target};
use crate::body::places::{is_place, place_root};
use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, Pat,
    PatKind, Stmt, StmtKind as S, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

type L = u32;
const MUT: u16 = 1;
const MOD: u16 = 2;
const DEEP: u16 = 4;
const WRIT: u16 = 8;
const KNOWN: u16 = 16;
const WEAK: u16 = 32;
const REAS: u16 = 64;
const MOVED: u16 = 128;
const ASG: u16 = 256;
const CHANGED: u16 = MUT | MOD | WEAK;

/// A place whose use mode follows a callee or a pattern.
#[derive(Debug)]
struct Site {
    at: u32,
    mode0: UseMode,
    copy: bool,
    can_mut: bool,
    /// What moving it takes from.
    mv: Option<L>,
    /// The bare local it is.
    local: Option<L>,
    /// What borrowing it mutably changes.
    muts: Vec<(L, u16)>,
    /// What its first modes say.
    init: Vec<(L, u16)>,
    init_moved: Option<L>,
}

#[derive(Debug)]
enum To {
    Fn(DefId),
    Slot(DefId, u32),
    Getter(Vec<DefId>, DefId),
    Fixed(Vec<PassMode>),
    None,
}

#[derive(Clone, Copy, Debug)]
enum Cb {
    None,
    Unknown,
    Closure(DefId),
    Fn(DefId),
}

/// The closure an argument is (`evidence::callback_of`).
#[derive(Clone, Copy, Debug)]
enum Held {
    No,
    Is(DefId, bool),
    Local(L),
}

#[derive(Debug)]
struct Arg {
    direct: Option<u32>,
    moves: Vec<u32>,
    move_esc: Vec<DefId>,
    made: Vec<DefId>,
    cb: Cb,
    inmem: bool,
    copy: bool,
    whole: bool,
    generic: bool,
    keep: bool,
    local_of: Option<L>,
    held: Held,
    fnref: Option<DefId>,
    roots: Vec<L>,
    eroots: Vec<L>,
    /// Bare local (its own `BorrowMut` changes what it holds).
    weak: Option<L>,
    is_local: bool,
    /// First-mode evidence below the site, doubted with it.
    below: Vec<(L, u16)>,
}

#[derive(Debug)]
struct Call {
    to: To,
    /// `New`: the constructor's `this` is not among the arguments.
    new: bool,
    def: Option<DefId>,
    std: bool,
    elem: u64,
    lent: u64,
    keep_lent: u64,
    may_keep: bool,
    /// The callee whose fixed modes count once the kept functions' rules are on.
    fixed_fn: bool,
    indirect: Option<(Held, bool)>,
    args: Vec<Arg>,
}

#[derive(Debug)]
struct Match {
    scrut: Option<u32>,
    root: Option<(L, bool)>,
    binds: Vec<(L, UseMode, bool)>,
}

#[derive(Debug)]
struct Cap {
    outer: L,
    inner: L,
    string: bool,
    copy: bool,
}

#[derive(Debug)]
struct FnLocal {
    l: L,
    is_fn: bool,
    generic: bool,
    param: bool,
    cap: Option<u32>,
    borrowed0: bool,
    keeps: bool,
}

#[derive(Default, Debug)]
pub(super) struct Note {
    locals: u32,
    is_std: bool,
    ctor: bool,
    has_this: bool,
    quiet: bool, // closure, async or generator: its params are not inferred
    fixed: bool,
    ruled: bool,
    params: Vec<(L, bool)>, // with whether its first mode borrows
    caps: Vec<Cap>,
    noncopy: u64,
    ev: Vec<(L, u16)>,
    muts_at: Vec<(L, u32)>,
    raw_moves: Vec<L>,
    copies: Vec<L>,
    sites: Vec<Site>,
    calls: Vec<Call>,
    made: Vec<(DefId, u32)>,
    refs: Vec<DefId>,
    escapes: Vec<DefId>,
    shaped: Vec<u32>,
    matches: Vec<Match>,
    loops: Vec<(L, L, bool)>,
    edges: Vec<(L, L, bool)>,
    rebind: Vec<(L, u32)>,
    cursor: Vec<L>,
    fnl: Vec<FnLocal>,
    held: Vec<(L, DefId)>,
}

/// Where the places of a note are in the body, for the comparison only.
#[derive(Default)]
struct Ptrs {
    sites: Vec<*const Expr>,
    binds: Vec<(u32, *const Pat)>,
}

struct Maker<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    n: Note,
    at: u32,
    soft: FxHashSet<velt_common::Span>,
    awaited: FxHashSet<velt_common::Span>,
    kinds: Vec<LocalKind>,
    nparams: std::ops::Range<usize>,
    /// Nodes a site speaks for.
    chain: FxHashSet<*const Expr>,
    skip: FxHashSet<*const Expr>,
    site_of: FxHashMap<*const Expr, u32>,
    ptrs: Ptrs,
    want_ptrs: bool,
}

fn uniq(v: Vec<LocalId>) -> Vec<L> {
    let mut v: Vec<L> = v.into_iter().map(|l| l.0).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn add(v: &mut Vec<(L, u16)>, l: L, f: u16) {
    match v.iter_mut().find(|(x, _)| *x == l) {
        Some((_, g)) => *g |= f,
        None => v.push((l, f)),
    }
}

impl Maker<'_, '_> {
    fn ev(&mut self, l: L, f: u16) {
        self.n.ev.push((l, f));
        if f & MUT != 0 {
            self.n.muts_at.push((l, self.at));
        }
    }

    /// What moving node `e` takes from (`infer::moved_roots`).
    fn mv(&self, e: &Expr) -> Option<L> {
        if let E::Local(l, _) = e.kind {
            if is_fn(self.cx, e.ty) {
                return Some(l.0);
            }
        }
        if self.soft.contains(&e.span) {
            return None;
        }
        match &e.kind {
            E::Local(l, _) => Some(l.0),
            E::Field { .. } | E::UnwrapSome(..) | E::UnwrapVariant { .. } => {
                match self.cx.is_string_value(e.ty) || through_class(self.cx, e) {
                    true => None,
                    false => place_root(e).map(|l| l.0),
                }
            }
            _ => None,
        }
    }

    /// The evidence of node `e` used as `BorrowMut`.
    fn mut_node(&self, e: &Expr, out: &mut Vec<(L, u16)>) {
        match &e.kind {
            E::Local(l, _) => add(out, l.0, MUT),
            E::Field { .. } | E::Index { .. } | E::UnwrapSome(..) => {
                for l in derived::roots(self.cx, e).locals {
                    add(out, l.0, DEEP | WRIT | MOD);
                }
            }
            _ => {}
        }
    }

    /// The site of place `e` (no conversion around it).
    fn site(&mut self, e: &Expr) -> Option<u32> {
        let mut e = e;
        while let E::Downcast(x) = &e.kind {
            e = x;
        }
        let p = e as *const Expr;
        if let Some(&s) = self.site_of.get(&p) {
            return Some(s);
        }
        let mode0 = current_mode(e)?;
        if patch::global_root(self.cx, e).is_some() {
            return None;
        }
        let mut s = Site {
            at: self.at,
            mode0,
            copy: self.cx.is_copy(e.ty),
            can_mut: mode0 == UseMode::Borrow
                && !(self.cx.frozen_reads && patch::frozen_part(self.cx, e)),
            mv: self.mv(e),
            local: match e.kind {
                E::Local(l, _) => Some(l.0),
                _ => None,
            },
            muts: vec![],
            init: vec![],
            init_moved: None,
        };
        if mode0 == UseMode::Move {
            s.init_moved = s.mv;
        }
        let mut cur = e;
        loop {
            self.chain.insert(cur as *const Expr);
            self.mut_node(cur, &mut s.muts);
            let m = match &cur.kind {
                E::Downcast(_) => None,
                _ => current_mode(cur),
            };
            if m == Some(UseMode::BorrowMut) {
                self.mut_node(cur, &mut s.init);
            }
            cur = match &cur.kind {
                E::Field { base, .. }
                | E::Index { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base) => base,
                _ => break,
            };
            // The base is another place's or value's own.
            if !matches!(
                cur.kind,
                E::Local(..)
                    | E::Field { .. }
                    | E::Index { .. }
                    | E::UnwrapSome(..)
                    | E::UnwrapVariant { .. }
                    | E::Downcast(_)
            ) {
                break;
            }
        }
        let i = self.n.sites.len() as u32;
        self.site_of.insert(p, i);
        self.n.sites.push(s);
        if self.want_ptrs {
            self.ptrs.sites.push(p);
        }
        Some(i)
    }

    /// What `infer::force_move` does with `e`.
    fn force(&mut self, e: &Expr, sites: &mut Vec<u32>, esc: &mut Vec<DefId>) {
        if let E::Block(_) | E::If { .. } | E::Match { .. } = &e.kind {
            let made = made_of(e);
            esc.extend(made.iter().copied());
            if matches!(e.kind, E::Block(_)) && !made.is_empty() {
                return;
            }
        }
        if matches!(e.kind, E::If { .. } | E::Match { .. } | E::Variant { .. })
            && holds_fn(self.cx, e.ty)
        {
            match &e.kind {
                E::If { then, els, .. } => {
                    self.force(then, sites, esc);
                    self.force(els, sites, esc);
                }
                E::Match { arms, .. } => {
                    for a in arms {
                        self.force(&a.body, sites, esc);
                    }
                }
                E::Variant { args, .. } => {
                    for a in args {
                        if holds_fn(self.cx, a.ty) {
                            self.force(a, sites, esc);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match &e.kind {
            E::Upcast(x) | E::Downcast(x) | E::WrapSome(x) => self.force(x, sites, esc),
            E::Closure(d) => esc.push(*d),
            _ if is_place(e) => sites.extend(self.site(e)),
            _ => {}
        }
    }

    fn held(&self, a: &Expr) -> Held {
        let mut a = a;
        while let E::Upcast(x) | E::Cast(x) = &a.kind {
            a = x;
        }
        match (&a.kind, self.cx.ty.kind(a.ty)) {
            (E::Closure(c), _) => Held::Is(*c, true),
            (_, TyKind::Closure(c)) => Held::Is(*c, false),
            (E::Local(l, _), _) if self.cx.frozen_reads => Held::Local(l.0),
            (E::Block(b), _) => match super::fn_values::converted(self.cx, b) {
                Some(x) => self.held(x),
                None => Held::No,
            },
            _ => Held::No,
        }
    }

    fn arg(&mut self, a: &Expr, def: bool, indirect: bool, any_held: bool) -> Arg {
        let (mut moves, mut move_esc) = (vec![], vec![]);
        self.force(a, &mut moves, &mut move_esc);
        let target = match &a.kind {
            E::Upcast(x) | E::Downcast(x) => &**x,
            _ => a,
        };
        let direct = match is_place(target) {
            true => self.site(target),
            false => None,
        };
        let mut below = vec![];
        // The places under a conversion in the argument's chain, doubted with it.
        let mut cur = a;
        loop {
            let (base, mode) = match &cur.kind {
                E::Local(_, m) => (None, *m),
                E::Field { base, mode, .. }
                | E::Index { base, mode, .. }
                | E::UnwrapSome(base, mode)
                | E::UnwrapVariant { expr: base, mode, .. } => (Some(base), *mode),
                E::Upcast(base) | E::Downcast(base) => (Some(base), UseMode::Borrow),
                _ => break,
            };
            if mode == UseMode::BorrowMut && self.chain.insert(cur as *const Expr) {
                self.mut_node(cur, &mut below);
            }
            let Some(base) = base else { break };
            cur = base;
        }
        let kind = self.cx.ty.kind(a.ty).clone();
        let cb = match &kind {
            TyKind::FnPtr { params, .. } if !params.iter().all(|t| self.cx.is_copy(*t)) => {
                match &a.kind {
                    E::Closure(d) => Cb::Closure(*d),
                    E::FnRef(d, _) => Cb::Fn(*d),
                    _ => Cb::Unknown,
                }
            }
            _ => Cb::None,
        };
        let copy = self.cx.is_copy(a.ty);
        let roots = match (def || indirect) && !copy {
            true => uniq(derived::roots(self.cx, a).locals),
            false => vec![],
        };
        let eroots = match any_held {
            true => {
                let mut r = derived::roots(self.cx, a).locals;
                r.extend(derived::elem_roots(self.cx, a).locals);
                uniq(r)
            }
            false => vec![],
        };
        let mut f = a;
        while let E::Upcast(x) | E::Cast(x) = &f.kind {
            f = x;
        }
        Arg {
            direct,
            moves,
            move_esc,
            made: made_of(a),
            cb,
            inmem: in_root_memory(a)
                || self.cx.frozen_reads && crate::body::places::frozen_root(a),
            copy,
            whole: is_whole(a),
            generic: false,
            keep: false,
            local_of: kept_fns::local_of(a).map(|l| l.0),
            held: self.held(a),
            fnref: match &f.kind {
                E::FnRef(d, _) => Some(*d),
                _ => None,
            },
            roots,
            eroots,
            weak: match indirect && in_root_memory(a) {
                true => place_root(a).map(|l| l.0),
                false => None,
            },
            is_local: matches!(a.kind, E::Local(..)),
            below,
        }
    }

    fn call(&mut self, e: &Expr, callee: &Callee, args: &[Expr]) {
        // A shaped record keeps the values it is given.
        if let [Expr {
            kind:
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::RecordShapeOf),
                    ..
                },
            ..
        }, Expr {
            kind: E::ArrayLit(values),
            ..
        }] = args
        {
            for v in values {
                let (mut sites, mut esc) = (vec![], made_of(v));
                self.force(v, &mut sites, &mut esc);
                self.n.shaped.extend(sites);
                self.n.escapes.extend(esc);
            }
        }
        if let Callee::Intrinsic(i) = callee {
            if let (Intrinsic::Clone | Intrinsic::Share, [a]) = (i, args) {
                if let E::Local(l, _) = a.kind {
                    self.n.copies.push(l.0);
                    if is_fn(self.cx, a.ty) {
                        self.ev(l.0, MOVED);
                    }
                }
            }
            return;
        }
        let target = call_target(self.cx, callee, args);
        let to = match &target {
            Some(Target::Fn(d)) => To::Fn(*d),
            Some(Target::Iface(d, slot)) => self.slot(*d, *slot),
            None => To::None,
        };
        let generic = kept_fns::generic_param_args(self.cx, callee, args);
        let returns_promise = matches!(self.cx.ty.kind(e.ty), TyKind::Promise(..));
        let keeps = match returns_promise && !self.awaited.contains(&e.span) {
            true => vec![true; args.len()],
            false => patch::generic_params(self.cx, callee, args),
        };
        let def = match callee {
            Callee::Def(d, _) => Some(*d),
            _ => None,
        };
        let over = matches!(target, Some(Target::Fn(m)) if super::by_program::may_override(self.cx, m));
        let info = def.map(|d| self.cx.fn_info(d));
        let std = info.is_some_and(|i| self.cx.modules[i.module].is_std);
        let lent = info.map_or(0, |i| i.lent_fn_params);
        let elem = match info.is_some_and(|i| {
            i.name.starts_with(velt_common::std_modules::CANONICAL_PREFIX)
                && [".reduce", ".reduceRight"].iter().any(|m| i.name.ends_with(m))
        }) {
            true => 1 << 1,
            false => u64::MAX,
        };
        let any_held =
            def.is_some() && args.iter().any(|a| !matches!(self.held(a), Held::No));
        let indirect = match callee {
            Callee::Indirect(c) => {
                let known = match &c.kind {
                    E::Local(l, _) if self.cx.frozen_reads => Held::Local(l.0),
                    E::Global(g) if self.cx.frozen_reads => {
                        match evidence::global_closure(self.cx, *g) {
                            Some(c) => Held::Is(c, false),
                            None => Held::No,
                        }
                    }
                    _ => Held::No,
                };
                let param =
                    matches!(&c.kind, E::Local(l, _) if self.nparams.contains(&(l.0 as usize)));
                Some((known, param))
            }
            _ => None,
        };
        let mut c = Call {
            to,
            new: false,
            def,
            std,
            elem,
            lent,
            keep_lent: kept_fns::lent_args(self.cx, callee),
            may_keep: patch::fixed_callee(self.cx, callee, args) || over,
            fixed_fn: matches!(target, Some(Target::Fn(m)) if self.cx.has_fixed_modes(m)),
            indirect,
            args: vec![],
        };
        for (k, a) in args.iter().enumerate() {
            let mut x = self.arg(a, def.is_some(), indirect.is_some(), any_held);
            x.generic = generic.get(k).copied().unwrap_or(false);
            x.keep = keeps.get(k).copied().unwrap_or(false);
            if x.generic {
                self.n.escapes.extend(x.made.iter().copied());
            }
            c.args.push(x);
        }
        self.n.calls.push(c);
    }

    fn slot(&mut self, iface: DefId, slot: u32) -> To {
        let Some(i) = self.cx.iface(iface) else {
            return To::None;
        };
        if let Some(k) = (slot as usize).checked_sub(i.methods.len() + i.fields.len()) {
            let n = i.fields.len() + i.methods.len();
            let v = match i.fields.get(k).map(|f| f.ty) {
                Some(ty) if self.cx.is_copy(ty) => PassMode::Copy,
                Some(_) => PassMode::Owned,
                None if k < n => PassMode::Owned,
                None => return To::None,
            };
            return To::Fixed(vec![PassMode::BorrowMut, v]);
        }
        if slot as usize >= i.methods.len() {
            let getters = (self.cx.impls.iter())
                .filter(|m| m.iface == iface && self.cx.has_impl(m))
                .filter_map(|m| m.methods.get(slot as usize).copied())
                .collect();
            return To::Getter(getters, iface);
        }
        To::Slot(iface, slot)
    }

    fn matched<'p>(&mut self, pats: impl Iterator<Item = &'p Pat>, scrutinee: &Expr) {
        struct Binds<'a>(&'a mut dyn FnMut(&Pat));
        impl Visit for Binds<'_> {
            fn pat(&mut self, p: &Pat) {
                (self.0)(p)
            }
        }
        let mut binds = vec![];
        let (kinds, want) = (&self.kinds, self.want_ptrs);
        let mut at = vec![];
        for p in pats {
            visit_ref::pat(
                p,
                &mut Binds(&mut |x: &Pat| {
                    if let PatKind::Binding(l, m) = &x.kind {
                        let bind = kinds.get(l.0 as usize) == Some(&LocalKind::Bind);
                        binds.push((l.0, *m, bind));
                        if want {
                            at.push(x as *const Pat);
                        }
                    }
                }),
            );
        }
        if binds.is_empty() {
            return;
        }
        let m = self.n.matches.len() as u32;
        self.ptrs.binds.extend(at.into_iter().map(|p| (m, p)));
        let root = place_root(scrutinee).map(|r| (r.0, in_root_memory(scrutinee)));
        let mut target = scrutinee;
        while let E::Upcast(x) | E::Downcast(x) = &target.kind {
            target = x;
        }
        let scrut = match current_mode(target) {
            Some(_) => self.site(target),
            None => None,
        };
        self.n.matches.push(Match { scrut, root, binds });
    }
}

fn borrowing(p: &Pat, out: &mut Vec<LocalId>) {
    evidence::borrowing_bindings(p, out)
}

impl Visit for Maker<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::ForOf {
                binding,
                iter,
                consume: false,
                ..
            } => {
                if let Some(r) = place_root(iter) {
                    let mut ls = vec![];
                    borrowing(binding, &mut ls);
                    let inside = in_root_memory(iter);
                    self.n.loops.extend(ls.into_iter().map(|l| (l.0, r.0, inside)));
                }
            }
            S::LetPat { pat, init } => self.matched(std::iter::once(pat), init),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        let p = e as *const Expr;
        let own = !self.chain.contains(&p);
        let skipped = self.skip.remove(&p);
        if own && !skipped && current_mode_own(e) == Some(UseMode::BorrowMut) {
            let mut out = vec![];
            self.mut_node(e, &mut out);
            for (l, f) in out {
                self.ev(l, f | KNOWN);
            }
        }
        if own && current_mode_own(e) == Some(UseMode::Move) {
            if let Some(l) = self.mv(e) {
                self.ev(l, MOVED);
            }
            if let E::Local(l, _) = e.kind {
                self.n.raw_moves.push(l.0);
            }
        }
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                self.skip.insert(&**place as *const Expr);
                if let E::Local(l, _) = place.kind {
                    self.ev(l.0, REAS | ASG);
                    return;
                }
                let base = match &place.kind {
                    E::Field { base, .. } | E::Index { base, .. } => Some(&**base),
                    _ => None,
                };
                if base.is_some_and(|b| derived::fresh(self.cx, b)) {
                    return;
                }
                let own_slot = base.is_some_and(|b| matches!(b.kind, E::Local(..)));
                let deep = if own_slot { 0 } else { DEEP };
                for l in derived::roots(self.cx, place).locals {
                    self.ev(l.0, deep | WRIT | KNOWN | MOD);
                }
            }
            E::Closure(d) => self.n.made.push((*d, self.at)),
            E::FnRef(d, _) => self.n.refs.push(*d),
            E::Match { scrutinee, arms } => self.matched(arms.iter().map(|a| &a.pat), scrutinee),
            E::Call { callee, args } => self.call(e, callee, args),
            E::New { def, args, .. } => {
                let ctor = self.cx.adt(*def).and_then(|a| a.ctor);
                let mut c = Call {
                    to: ctor.map_or(To::None, To::Fn),
                    new: true,
                    def: None,
                    std: false,
                    elem: 0,
                    lent: 0,
                    keep_lent: 0,
                    may_keep: false,
                    fixed_fn: false,
                    indirect: None,
                    args: vec![],
                };
                // Without a constructor nothing follows a callee; what is doubted still is.
                for a in args {
                    let mut x = self.arg(a, false, false, false);
                    if ctor.is_none() {
                        x.cb = Cb::None;
                    }
                    c.args.push(x);
                }
                self.n.calls.push(c);
            }
            _ => {}
        }
    }
}

fn current_mode_own(e: &Expr) -> Option<UseMode> {
    match &e.kind {
        E::Upcast(_) | E::Downcast(_) => None,
        _ => current_mode(e),
    }
}

fn awaited(b: &Block) -> FxHashSet<velt_common::Span> {
    let mut out = FxHashSet::default();
    visit_ref::exprs(b, &mut |e: &Expr| {
        if let E::Await(x) = &e.kind {
            if matches!(x.kind, E::Call { .. }) {
                out.insert(x.span);
            }
        }
    });
    out
}

fn make(
    cx: &mut Ctx,
    d: DefId,
    f: &mut FnDef,
    disposes: &super::exclusive::Disposes,
    want_ptrs: bool,
) -> (Note, Ptrs) {
    let info = cx.fn_info(d);
    let borrows = |m: PassMode| matches!(m, PassMode::Borrow | PassMode::BorrowMut);
    let mut n = Note {
        locals: f.body.locals.len() as u32,
        is_std: cx.modules[info.module].is_std,
        ctor: info.kind == FnKind::Ctor,
        has_this: info.this.is_some(),
        quiet: info.kind == FnKind::Closure || info.is_async || info.is_generator,
        fixed: cx.has_fixed_modes(d),
        params: (f.params.iter().enumerate())
            .map(|(i, p)| (p.local.0, i >= f.captures.len() && borrows(p.mode)))
            .collect(),
        ..Note::default()
    };
    for (k, p) in f.params[f.captures.len()..].iter().enumerate().take(64) {
        if p.mode != PassMode::Copy {
            n.noncopy |= 1 << k;
        }
    }
    let kinds = info.local_kinds.clone();
    let keeps = info.keeps_fn_params;
    let soft = info.soft_moves.iter().copied().collect();
    for c in &f.captures {
        let ty = f.body.locals[c.inner.0 as usize].ty;
        n.caps.push(Cap {
            outer: c.outer.0,
            inner: c.inner.0,
            string: cx.is_string_value(ty),
            copy: cx.is_copy(ty),
        });
    }
    for (i, l) in f.body.locals.iter().enumerate() {
        let kind = kinds.get(i);
        if !matches!(kind, Some(LocalKind::Param | LocalKind::Capture)) {
            continue;
        }
        let (is_fn, generic) = (is_fn(cx, l.ty), cx.has_type_params(l.ty));
        if !is_fn && !generic {
            continue;
        }
        let at = LocalId(i as u32);
        n.ruled |= is_fn;
        n.fnl.push(FnLocal {
            l: i as u32,
            is_fn,
            generic,
            param: kind == Some(&LocalKind::Param),
            cap: f.captures.iter().position(|c| c.inner == at).map(|k| k as u32),
            // A capture's mode is not the note's: the passes in front may change it.
            borrowed0: f.params[f.captures.len()..]
                .iter()
                .any(|p| p.local == at && borrows(p.mode)),
            keeps,
        });
    }
    let aw = match f.is_async {
        true => awaited(&f.body.block),
        false => FxHashSet::default(),
    };
    let mut m = Maker {
        n,
        at: 0,
        soft,
        awaited: aw,
        kinds,
        nparams: f.captures.len()..f.params.len(),
        chain: FxHashSet::default(),
        skip: FxHashSet::default(),
        site_of: FxHashMap::default(),
        ptrs: Ptrs::default(),
        want_ptrs,
        cx,
    };
    for (i, s) in f.body.block.stmts.iter().enumerate() {
        m.at = i as u32;
        if let S::Expr(Expr {
            kind: E::Assign { place, .. },
            ..
        }) = &s.kind
        {
            if let E::Local(l, _) = place.kind {
                if m.nparams.contains(&(l.0 as usize)) && !m.n.rebind.iter().any(|r| r.0 == l.0) {
                    m.n.rebind.push((l.0, i as u32));
                }
            }
        }
        visit_ref::stmt(s, &mut m);
    }
    m.at = u32::MAX;
    if let Some(v) = &f.body.block.value {
        visit_ref::expr(v, &mut m);
    }
    let (mut n, ptrs) = (m.n, m.ptrs);
    // One entry per local.
    n.ev.sort_unstable();
    n.ev.dedup_by(|b, a| {
        let same = a.0 == b.0;
        if same {
            a.1 |= b.1;
        }
        same
    });
    if n.rebind.is_empty() {
        n.muts_at = vec![];
    }
    n.raw_moves.retain(|l| n.fnl.iter().any(|f| f.l == *l));
    n.copies.retain(|l| n.fnl.iter().any(|f| f.l == *l));
    n.ruled |= !n.made.is_empty();
    n.refs.sort_unstable();
    n.refs.dedup();
    n.cursor = (super::exclusive::cursor_param_moves(cx, disposes, f).into_iter())
        .map(|l| l.0)
        .collect();
    if !n.is_std {
        for e in derived::edges(cx, f) {
            if let Some(x) = e.src {
                n.edges.push((e.bound.0, x.0, e.held));
            }
        }
        n.edges.sort_unstable();
        n.edges.dedup();
    }
    if cx.frozen_reads && !n.made.is_empty() {
        n.held = lets(&f.body.block);
    }
    match broken().as_str() {
        "edges" => n.edges.clear(),
        "matches" => n.matches.clear(),
        "loops" => n.loops.clear(),
        "cursor" => n.cursor.clear(),
        "rebind" => n.rebind.clear(),
        "callback" => (n.calls.iter_mut().flat_map(|c| &mut c.args)).for_each(|a| a.cb = Cb::None),
        "held" => (n.calls.iter_mut().flat_map(|c| &mut c.args)).for_each(|a| a.held = Held::No),
        "generic" => n.escapes.clear(),
        "getter" => (n.calls.iter_mut()).for_each(|c| {
            if matches!(c.to, To::Getter(..)) {
                c.to = To::None;
            }
        }),
        _ => {}
    }
    (n, ptrs)
}

/// Without what no parameter, capture or closure can come to know: the body's own uses follow the
/// callees once the modes are written.
fn lean(n: &mut Note) {
    let mut rel = vec![false; n.locals as usize];
    n.params.iter().for_each(|p| rel[p.0 as usize] = true);
    n.caps.iter().for_each(|c| rel[c.inner as usize] = true);
    // The local a closure is held in, in a program with `shared` values.
    n.held.iter().for_each(|h| rel[h.0 as usize] = true);
    loop {
        let mut grew = false;
        let mut to = |rel: &mut Vec<bool>, b: L, x: L| {
            if rel[x as usize] && !rel[b as usize] {
                rel[b as usize] = true;
                grew = true;
            }
        };
        n.loops.iter().for_each(|l| to(&mut rel, l.0, l.1));
        n.edges.iter().for_each(|e| to(&mut rel, e.0, e.1));
        for m in &n.matches {
            for b in &m.binds {
                if let Some(r) = m.root {
                    to(&mut rel, b.0, r.0);
                }
                if let Some(l) = m.scrut.and_then(|s| n.sites[s as usize].mv) {
                    to(&mut rel, b.0, l);
                }
            }
        }
        if !grew {
            break;
        }
    }
    let r = |l: L| rel[l as usize];
    n.ev.retain(|e| r(e.0));
    n.muts_at.retain(|e| r(e.0));
    n.loops.retain(|l| r(l.1));
    n.edges.retain(|e| r(e.1));
    let mut new = vec![u32::MAX; n.sites.len()];
    let mut sites = vec![];
    for (i, mut s) in std::mem::take(&mut n.sites).into_iter().enumerate() {
        s.muts.retain(|e| r(e.0));
        s.init.retain(|e| r(e.0));
        s.mv = s.mv.filter(|l| r(*l));
        s.init_moved = s.init_moved.filter(|l| r(*l));
        s.local = s.local.filter(|l| r(*l));
        if s.mv.is_some() || s.local.is_some() || !s.muts.is_empty() || !s.init.is_empty() {
            new[i] = sites.len() as u32;
            sites.push(s);
        }
    }
    n.sites = sites;
    let to = |s: u32| Some(new[s as usize]).filter(|s| *s != u32::MAX);
    n.shaped = n.shaped.iter().filter_map(|s| to(*s)).collect();
    for m in &mut n.matches {
        m.scrut = m.scrut.and_then(to);
        m.root = m.root.filter(|x| r(x.0));
        m.binds.retain(|b| r(b.0));
    }
    n.matches.retain(|m| !m.binds.is_empty() && (m.scrut.is_some() || m.root.is_some()));
    for c in &mut n.calls {
        for a in &mut c.args {
            a.direct = a.direct.and_then(to);
            a.moves = a.moves.iter().filter_map(|s| to(*s)).collect();
            a.roots.retain(|l| r(*l));
            a.eroots.retain(|l| r(*l));
            a.below.retain(|e| r(e.0));
            a.weak = a.weak.filter(|l| r(*l));
            a.local_of = a.local_of.filter(|l| n.fnl.iter().any(|f| f.l == *l));
        }
        let direct = c.args.iter().filter(|a| a.direct.is_some()).count();
        for a in &mut c.args {
            // Only another argument feels a callback.
            if direct == usize::from(a.direct.is_some()) {
                a.cb = Cb::None;
            }
        }
    }
    n.calls.retain(|c| {
        c.args.iter().any(|a| {
            a.direct.is_some()
                || !a.moves.is_empty()
                || !a.move_esc.is_empty()
                || !a.made.is_empty()
                || !a.roots.is_empty()
                || !a.eroots.is_empty()
                || !a.below.is_empty()
                || a.weak.is_some()
                || a.local_of.is_some()
        })
    });
    let mut refs: Vec<DefId> = vec![];
    for a in n.calls.iter().flat_map(|c| &c.args) {
        if let Cb::Fn(d) = a.cb {
            refs.push(d);
        }
        refs.extend(a.fnref);
    }
    n.refs = refs;
}

fn vi(x: u32) -> usize {
    match x {
        0..=0x7f => 1,
        0x80..=0x3fff => 2,
        _ => 3,
    }
}

/// What a note takes written out: lists with their length, numbers in as many bytes as they
/// need, functions in four.
fn packed(n: &Note) -> usize {
    let ls = |v: &[L]| 1 + v.iter().map(|l| vi(*l)).sum::<usize>();
    let evs = |v: &[(L, u16)]| 1 + v.iter().map(|l| vi(l.0) + 2).sum::<usize>();
    let mut b = 4 + n.params.len() + 1;
    b += 1 + n.caps.iter().map(|c| vi(c.outer) + 1).sum::<usize>();
    b += evs(&n.ev) + 1 + n.muts_at.iter().map(|m| vi(m.0) + vi(m.1)).sum::<usize>();
    b += ls(&n.raw_moves) + ls(&n.copies) + ls(&n.shaped) + ls(&n.cursor);
    b += 1 + n.made.len() * 5 + 1 + n.escapes.len() * 4;
    b += 1 + n.loops.iter().map(|l| vi(l.0) + vi(l.1) + 1).sum::<usize>();
    b += 1 + n.edges.iter().map(|l| vi(l.0) + vi(l.1) + 1).sum::<usize>();
    b += 1 + n.rebind.iter().map(|m| vi(m.0) + vi(m.1)).sum::<usize>();
    b += 1 + n.fnl.len() * 3 + 1 + n.held.len() * 5;
    b += 1 + (n.sites.iter())
        .map(|s| 2 + 2 + vi(s.at) + evs(&s.muts) + usize::from(!s.init.is_empty()) * evs(&s.init))
        .sum::<usize>();
    b += 1 + (n.matches.iter())
        .map(|m| 3 + m.binds.iter().map(|b| vi(b.0) + 1).sum::<usize>())
        .sum::<usize>();
    for c in &n.calls {
        b += 1 + 4 + 1;
        for a in &c.args {
            // Flags, then what there is.
            b += 2 + 2 * usize::from(a.direct.is_some()) + a.moves.len();
            b += 4 * (a.move_esc.len() + a.made.len()) + a.roots.iter().map(|l| vi(*l)).sum::<usize>();
            b += a.eroots.len() + 3 * a.below.len();
        }
    }
    b
}

fn is_lean() -> bool {
    std::env::var_os("VELT_NOTES_LEAN").is_some()
}

/// `const g = <closure>` (`evidence::closure_locals`).
fn lets(b: &Block) -> Vec<(L, DefId)> {
    struct V(Vec<(L, DefId)>);
    impl Visit for V {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            {
                let mut e = init;
                while let E::Upcast(x) | E::Cast(x) = &e.kind {
                    e = x;
                }
                if let E::Closure(c) = e.kind {
                    self.0.push((local.0, c));
                }
            }
        }
    }
    let mut v = V(vec![]);
    visit_ref::block(b, &mut v);
    v.0
}

/// What callers may see of a function.
#[derive(Clone, Default, Debug)]
struct Sum {
    modes: Vec<PassMode>,
    caps: Vec<PassMode>,
    esc: bool,
    mp: u64,
    wp: u64,
    kp: u64,
    mc: u64,
    wc: u64,
    kc: u64,
    lmut: Vec<bool>,
    soft: Vec<usize>,
}

/// How the sum goes about it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// As today's fixpoint, visit for visit.
    Today,
    /// The same, the functions in another order (callees first still).
    Shuffled,
    /// A change through a binding counts whether or not the binding takes its value.
    Alias,
    /// What is moved in the whole program first, then what is changed (and as `Alias`).
    Two,
    /// The same, callers first.
    TwoBack,
}

impl Way {
    pub(super) const ALL: [Way; 5] =
        [Way::Today, Way::Shuffled, Way::Alias, Way::Two, Way::TwoBack];

    fn name(self) -> &'static str {
        match self {
            Way::Today => "today",
            Way::Shuffled => "shuffled",
            Way::Alias => "alias",
            Way::Two => "two",
            Way::TwoBack => "two-back",
        }
    }

    fn two(self) -> bool {
        matches!(self, Way::Two | Way::TwoBack)
    }
}

pub(super) struct Trial {
    fns: Vec<DefId>,
    notes: Vec<Note>,
    at: Vec<u32>,
    ptrs: Vec<Ptrs>,
    sums: Vec<Option<Sum>>,
    slots: FxHashMap<(DefId, u32), Vec<PassMode>>,
    flips: Vec<Vec<bool>>,
    states: Vec<Vec<u8>>,
    on: bool,
    forced: FxHashSet<(DefId, L)>,
    parents: FxHashMap<DefId, DefId>,
    evals: usize,
    way: Way,
    times: [f64; 4],
    bytes: usize,
    /// std's functions raised so far, with the modes seen; the time their notes took to make.
    seen: FxHashMap<DefId, Vec<PassMode>>,
    seen_slots: FxHashMap<(DefId, u32), Vec<PassMode>>,
    added: Option<FxHashMap<DefId, Vec<DefId>>>,
    moves_only: bool,
    raised: usize,
    /// Those whose note was another one before the passes in front.
    late: Vec<String>,
    packed: usize,
}

const INIT: u8 = 0;
const MUTB: u8 = 1;
const MOVE: u8 = 2;
const COPY: u8 = 3;

fn first_sum(cx: &Ctx, d: DefId) -> Sum {
    let i = cx.fn_info(d);
    let mut s = Sum {
        modes: patch::modes_of(cx, d),
        esc: i.escaping,
        mp: i.modified_params,
        wp: i.written_params,
        kp: i.known_params,
        mc: i.modified_captures,
        wc: i.written_captures,
        kc: i.known_captures,
        soft: i.soft_params.clone(),
        ..Sum::default()
    };
    if let Some(Def::Fn(f)) = cx.defs.get(d.0 as usize).and_then(|d| d.as_ref()) {
        s.caps = f.captures.iter().map(|c| c.mode).collect();
        s.lmut = (f.params.iter()).map(|p| f.body.locals[p.local.0 as usize].mutable).collect();
    }
    s
}

impl Trial {
    fn note(&self, d: DefId) -> Option<&Note> {
        match self.at.get(d.0 as usize) {
            Some(&i) if i != u32::MAX => Some(&self.notes[i as usize]),
            _ => None,
        }
    }

    fn sum(&mut self, cx: &Ctx, d: DefId) -> &mut Sum {
        self.sums[d.0 as usize].get_or_insert_with(|| first_sum(cx, d))
    }

    fn escape(&mut self, cx: &Ctx, c: DefId) -> bool {
        let i = self.at[c.0 as usize] as usize;
        let s = self.sums[c.0 as usize].get_or_insert_with(|| first_sum(cx, c));
        if s.esc {
            return false;
        }
        s.esc = true;
        if let Some(n) = self.notes.get(i) {
            for (k, m) in s.caps.iter_mut().enumerate() {
                *m = match *m {
                    PassMode::Borrow if n.caps[k].copy => PassMode::Copy,
                    PassMode::Borrow | PassMode::BorrowMut => PassMode::Owned,
                    m => m,
                };
            }
        }
        true
    }

    /// The parameter `l` of `d` comes from (`kept_fns::root`).
    fn root(&self, cx: &Ctx, d: DefId, l: L) -> Option<(DefId, L)> {
        let (mut d, mut l) = (d, l);
        for _ in 0..64 {
            match cx.fn_info(d).local_kinds.get(l as usize) {
                Some(LocalKind::Param) => return Some((d, l)),
                Some(LocalKind::Capture) => {
                    l = self.note(d)?.caps.iter().find(|c| c.inner == l)?.outer;
                    d = *self.parents.get(&d)?;
                }
                Some(LocalKind::Let | LocalKind::Const | LocalKind::Using | LocalKind::Temp) => {
                    return None
                }
                _ => return Some((d, l)),
            }
        }
        Some((d, l))
    }

    fn sharable(&self, cx: &Ctx, d: DefId, l: L) -> bool {
        let Some((rd, rl)) = self.root(cx, d, l) else {
            return true;
        };
        if !self.on || cx.fn_info(rd).local_kinds.get(rl as usize) != Some(&LocalKind::Param) {
            return false;
        }
        let Some(n) = self.note(rd) else { return false };
        n.fixed
            || self.forced.contains(&(rd, rl))
            || n.params.iter().any(|p| p.0 == rl && !p.1)
    }

    /// `fn_values::borrowed_fn_locals`, or with `generic` `kept_fns::borrowed_generic_locals` too.
    fn borrowed(&self, cx: &Ctx, d: DefId, n: &Note, generic: bool) -> Vec<L> {
        let caps = self.sums[d.0 as usize].as_ref().map(|s| &s.caps);
        (n.fnl.iter())
            .filter(|f| {
                let borrows = match f.cap {
                    Some(k) => matches!(
                        caps.and_then(|c| c.get(k as usize)),
                        Some(PassMode::Borrow | PassMode::BorrowMut)
                    ),
                    None => f.param && f.borrowed0,
                };
                borrows
                    && (f.is_fn && !(f.keeps && f.param) && !self.sharable(cx, d, f.l)
                        || generic && f.generic)
            })
            .map(|f| f.l)
            .collect()
    }

    fn exposed(&self, d: DefId, n: &Note, borrowed: &[L], to_fixed: bool) -> Vec<L> {
        let mut out: Vec<L> = vec![];
        out.extend(n.raw_moves.iter().chain(&n.copies));
        let st = &self.states[self.at[d.0 as usize] as usize];
        for (s, &m) in n.sites.iter().zip(st) {
            let moved = m == MOVE || m == INIT && s.mode0 == UseMode::Move;
            out.extend(s.local.filter(|_| moved));
        }
        if to_fixed {
            for c in &n.calls {
                let all = c.may_keep || self.on && c.fixed_fn;
                for (k, a) in c.args.iter().enumerate() {
                    let kept = (all || a.generic) && (k >= 64 || c.keep_lent & (1 << k) == 0);
                    out.extend(a.local_of.filter(|_| kept && !c.new));
                }
            }
        }
        for (c, _) in &n.made {
            if let (Some(s), Some(cn)) = (&self.sums[c.0 as usize], self.note(*c)) {
                if s.esc {
                    let own = cn.caps.iter().zip(&s.caps).filter(|(_, m)| **m == PassMode::Owned);
                    out.extend(own.map(|(c, _)| c.outer));
                }
            }
        }
        out.retain(|l| borrowed.contains(l));
        out.sort_unstable();
        out.dedup();
        out
    }

    fn reassigns(&self, c: DefId, l: L, depth: u32) -> bool {
        if depth > 16 {
            return true;
        }
        let Some(n) = self.note(c) else { return false };
        if n.ev.iter().any(|(x, f)| *x == l && f & ASG != 0) {
            return true;
        }
        n.made.iter().any(|&(k, _)| {
            let (Some(kn), Some(s)) = (self.note(k), &self.sums[k.0 as usize]) else {
                return false;
            };
            (kn.caps.iter().zip(&s.caps))
                .filter(|(c, m)| c.outer == l && **m == PassMode::BorrowMut)
                .any(|(c, _)| self.reassigns(k, c.inner, depth + 1))
        })
    }

    fn closure_changes(&mut self, cx: &Ctx, c: DefId) -> u64 {
        let ncap = self.note(c).map_or(0, |n| n.caps.len());
        let s = self.sum(cx, c);
        let ncap = ncap.max(s.caps.len());
        let m = (s.lmut.iter().skip(ncap).take(64).enumerate())
            .filter(|(_, m)| **m)
            .fold(0u64, |b, (k, _)| b | 1 << k);
        s.mp | m
    }

    /// One visit; whether what others read of `d` changed.
    fn eval(&mut self, cx: &Ctx, d: DefId, forced_out: &mut Vec<DefId>) -> bool {
        self.evals += 1;
        let ix = self.at[d.0 as usize] as usize;
        let n = std::mem::take(&mut self.notes[ix]);
        let r = self.eval_note(cx, d, ix, &n);
        self.notes[ix] = n;
        if self.on {
            let borrowed = self.borrowed(cx, d, &self.notes[ix], false);
            if !borrowed.is_empty() {
                for l in self.exposed(d, &self.notes[ix], &borrowed, true) {
                    let Some((rd, rl)) = self.root(cx, d, l) else { continue };
                    let param =
                        cx.fn_info(rd).local_kinds.get(rl as usize) == Some(&LocalKind::Param);
                    if param && !cx.has_fixed_modes(rd) && self.forced.insert((rd, rl)) {
                        forced_out.push(rd);
                    }
                }
            }
        }
        r
    }

    fn eval_note(&mut self, cx: &Ctx, d: DefId, ix: usize, n: &Note) -> bool {
        let mut changed = false;
        for &c in &n.escapes {
            changed |= self.escape(cx, c);
        }
        let borrowed: Vec<L> = match n.fnl.is_empty() || n.made.is_empty() {
            true => vec![],
            false => {
                self.borrowed_of(cx, d, n)
            }
        };
        let mut st = std::mem::take(&mut self.states[ix]);
        let before = st.clone();
        for &s in &n.shaped {
            st[s as usize] = moved(&n.sites[s as usize]);
        }
        // The calls follow their callees (`patch::patch_calls`).
        for c in &n.calls {
            if c.may_keep || self.on && c.fixed_fn {
                for (k, a) in c.args.iter().enumerate() {
                    if k < 64 && c.keep_lent & (1 << k) != 0 {
                        continue;
                    }
                    for &m in &a.made {
                        let forwards = !borrowed.is_empty()
                            && self
                                .note(m)
                                .is_some_and(|x| x.caps.iter().any(|c| borrowed.contains(&c.outer)));
                        if !forwards || self.on || a.keep {
                            changed |= self.escape(cx, m);
                        }
                    }
                }
            }
            for (i, a) in c.args.iter().enumerate() {
                let m = match &c.to {
                    To::Fn(f) => {
                        let at = i + usize::from(c.new);
                        self.sum(cx, *f).modes.get(at).copied()
                    }
                    To::Slot(d, s) => self.slot(cx, *d, *s).get(i).copied(),
                    To::Fixed(m) => m.get(i).copied(),
                    To::Getter(g, _) => {
                        let m = i == 0
                            && g.iter().any(|&g| {
                                self.sum(cx, g).modes.first() == Some(&PassMode::BorrowMut)
                            });
                        m.then_some(PassMode::BorrowMut)
                    }
                    To::None => None,
                };
                match m {
                    Some(PassMode::Owned) => {
                        for &s in &a.moves {
                            st[s as usize] = moved(&n.sites[s as usize]);
                        }
                        for &x in &a.move_esc {
                            changed |= self.escape(cx, x);
                        }
                    }
                    Some(PassMode::BorrowMut) if !self.moves_only => borrow(n, a, &mut st),
                    _ => {}
                }
            }
            // The callback rule.
            let kinds: Vec<u8> = (c.args.iter().enumerate())
                .map(|(i, a)| match a.cb {
                    _ if i < 64 && c.lent & (1 << i) != 0 => 0,
                    Cb::None => 0,
                    Cb::Unknown => 1,
                    Cb::Closure(d) => {
                        let (k, nc) = (self.note(d)).map_or((0, 0), |n| (n.caps.len(), n.noncopy));
                        let s = self.sum(cx, d);
                        let hit = (s.lmut.iter().skip(k).take(64).enumerate())
                            .any(|(i, m)| *m && nc & (1 << i) != 0);
                        2 * u8::from(hit)
                    }
                    Cb::Fn(d) => {
                        let hit = match self.sums[d.0 as usize].is_some() {
                            true => {
                                let skip = usize::from(cx.fn_info(d).this.is_some());
                                self.sum(cx, d).modes[skip..].contains(&PassMode::BorrowMut)
                            }
                            false => cx.own_param_modes(d).contains(&PassMode::BorrowMut),
                        };
                        2 * u8::from(hit)
                    }
                })
                .collect();
            if !self.moves_only && kinds.iter().any(|k| *k > 0) {
                for (i, a) in c.args.iter().enumerate() {
                    let o = (kinds.iter().enumerate()).filter(|(j, _)| *j != i).map(|(_, k)| *k);
                    match o.max().unwrap_or(0) {
                        2 => borrow(n, a, &mut st),
                        1 if a.inmem => borrow(n, a, &mut st),
                        _ => {}
                    }
                }
            }
        }
        changed |= st != before;
        let mut flips = std::mem::take(&mut self.flips[ix]);
        loop {
            let mut v = self.moves(cx, d, n, &st);
            let v0 = v.clone();
            let mut cursor = n.cursor.clone();
            cursor.retain(|l| {
                !(n.sites.iter().zip(&st)).any(|(s, m)| *m == MOVE && s.local == Some(*l))
            });
            self.states[ix] = st;
            changed |= self.apply(cx, d, n, &mut v, &flips, ix, &cursor);
            st = std::mem::take(&mut self.states[ix]);
            let mut k = 0;
            let mut again = false;
            for m in &n.matches {
                let mut any = false;
                for &(l, m0, bind) in &m.binds {
                    let owns = v0[l as usize] & (MOVED | ASG) != 0;
                    if m0 == UseMode::Borrow && bind && owns && !flips[k] {
                        flips[k] = true;
                        again = true;
                    }
                    any |= flips[k] || m0 == UseMode::Move;
                    k += 1;
                }
                if let Some(s) = m.scrut.filter(|_| any) {
                    let now = st[s as usize];
                    let site = &n.sites[s as usize];
                    if now != MOVE && !(now == INIT && site.mode0 == UseMode::Move) {
                        st[s as usize] = MOVE;
                        again = true;
                    }
                }
            }
            if !again {
                break;
            }
            changed = true;
        }
        self.states[ix] = st;
        self.flips[ix] = flips;
        changed
    }

    fn borrowed_of(&mut self, cx: &Ctx, d: DefId, n: &Note) -> Vec<L> {
        // `root` and `sharable` read `d`'s captures and params: from `n`, which is taken out.
        let ix = self.at[d.0 as usize] as usize;
        let small = Note {
            caps: (n.caps.iter())
                .map(|c| Cap {
                    outer: c.outer,
                    inner: c.inner,
                    string: c.string,
                    copy: c.copy,
                })
                .collect(),
            params: n.params.clone(),
            fixed: n.fixed,
            ..Note::default()
        };
        self.notes[ix] = small;
        self.borrowed(cx, d, n, false)
    }

    fn slot(&mut self, cx: &Ctx, iface: DefId, slot: u32) -> &mut Vec<PassMode> {
        self.slots.entry((iface, slot)).or_insert_with(|| {
            let Some((this, params)) = cx.slot_modes(iface, slot as usize) else {
                return vec![];
            };
            let this = match this {
                true => PassMode::BorrowMut,
                false => PassMode::Borrow,
            };
            std::iter::once(this).chain(params).collect()
        })
    }

    /// The first evidence and what is moved from.
    fn moves(&mut self, cx: &Ctx, d: DefId, n: &Note, st: &[u8]) -> Vec<u16> {
        let mut v = vec![0u16; n.locals as usize];
        for &(l, f) in &n.ev {
            v[l as usize] |= f;
        }
        for (s, m) in n.sites.iter().zip(st) {
            let l = match *m {
                INIT => s.init_moved,
                MOVE => s.mv,
                _ => None,
            };
            if let Some(l) = l {
                v[l as usize] |= MOVED;
            }
        }
        for &(c, _) in &n.made {
            self.sum(cx, c);
            if let (Some(cn), Some(s)) = (self.note(c), &self.sums[c.0 as usize]) {
                for (c, m) in cn.caps.iter().zip(&s.caps) {
                    if *m == PassMode::Owned && !c.string {
                        v[c.outer as usize] |= MOVED;
                    }
                }
            }
        }
        if !self.forced.is_empty() {
            for p in &n.params {
                if self.forced.contains(&(d, p.0)) {
                    v[p.0 as usize] |= MOVED;
                }
            }
        }
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        cx: &Ctx,
        d: DefId,
        n: &Note,
        v: &mut [u16],
        flips: &[bool],
        ix: usize,
        cursor: &[L],
    ) -> bool {
        let st = std::mem::take(&mut self.states[ix]);
        let ncap = n.caps.len();
        let mut own = self.sum(cx, d).clone();
        let before = own.clone();
        // Owned parameters (`infer::infer_body`).
        for (i, &(l, borrows)) in n.params.iter().enumerate().skip(ncap) {
            if n.fixed
                || !borrows
                || v[l as usize] & MOVED == 0
                || cursor.contains(&l)
                || n.ctor && n.has_this && i == 0
            {
                continue;
            }
            if let Some(m) = own.modes.get_mut(i - ncap) {
                *m = PassMode::Owned;
            }
        }
        self.evidence(cx, n, v, &st);
        let mut alias: Vec<(L, L, bool)> = n.loops.clone();
        let mut k = 0;
        for m in &n.matches {
            for &(l, m0, _) in &m.binds {
                if let Some((r, inside)) = m.root {
                    if m0 != UseMode::Move && m0 != UseMode::Copy
                        && (!flips[k] || self.way == Way::Alias || self.way.two())
                    {
                        alias.push((l, r, inside));
                    }
                }
                k += 1;
            }
        }
        let of: FxHashMap<L, (L, bool)> = alias.iter().map(|&(l, r, i)| (l, (r, i))).collect();
        let through = |v: &mut [u16], flag: u16, more: u16, inmem: bool| {
            if of.is_empty() {
                return;
            }
            let from: Vec<L> = of.keys().copied().filter(|l| v[*l as usize] & flag != 0).collect();
            for start in from {
                let mut l = start;
                for _ in 0..of.len() {
                    match of.get(&l) {
                        Some(&(r, inside)) if r != l && (inside || !inmem) => {
                            v[r as usize] |= flag | more;
                            l = r;
                        }
                        _ => break,
                    }
                }
            }
        };
        through(v, MUT, WRIT, false);
        through(v, WEAK, WRIT, true);
        through(v, MOD, WRIT, false);
        through(v, KNOWN, 0, false);
        if !n.is_std {
            for _ in 0..=n.locals {
                let mut grew = false;
                for &(b, x, held) in &n.edges {
                    let bv = v[b as usize];
                    let hit = match held {
                        true => bv & DEEP != 0,
                        false => bv & CHANGED != 0,
                    };
                    if hit {
                        let x = &mut v[x as usize];
                        let was = *x;
                        *x |= MOD | WRIT | DEEP | bv & KNOWN;
                        grew |= was & CHANGED == 0 || was & DEEP == 0 || (*x & !was) & KNOWN != 0;
                    }
                }
                if !grew {
                    break;
                }
                through(v, MOD, WRIT, false);
                through(v, KNOWN, 0, false);
            }
        }
        // The modes (`mutation::apply`).
        if self.moves_only {
            if !n.quiet && !n.fixed {
                for (i, &(l, _)) in n.params.iter().enumerate().skip(ncap) {
                    let this = n.has_this && i == 0;
                    let m = &mut own.modes[i - ncap];
                    let borrows = matches!(*m, PassMode::Borrow | PassMode::BorrowMut);
                    if !this && borrows && v[l as usize] & REAS != 0 {
                        *m = PassMode::Owned;
                    }
                }
            }
            let changed = own.modes != before.modes;
            self.sums[d.0 as usize] = Some(own);
            self.states[ix] = st;
            return changed;
        }
        for (i, &(l, _)) in n.params.iter().enumerate() {
            if v[l as usize] & (MUT | WEAK | REAS) != 0 {
                own.lmut[i] = true;
            }
        }
        for (k, c) in n.caps.iter().enumerate() {
            let e = v[c.inner as usize];
            if e & MUT != 0 {
                own.caps[k] = match own.caps[k] {
                    PassMode::Borrow | PassMode::Copy if !own.esc => PassMode::BorrowMut,
                    PassMode::Copy => PassMode::Owned,
                    m => m,
                };
                own.lmut[k] = true;
            }
            if k < 64 {
                own.mc |= u64::from(e & (MOD | MUT) != 0) << k;
                own.wc |= u64::from(e & (WRIT | MUT) != 0) << k;
                own.kc |= u64::from(e & KNOWN != 0) << k;
            }
        }
        for (k, &(l, _)) in n.params[ncap..].iter().enumerate().take(64) {
            let e = v[l as usize];
            own.wp |= u64::from(e & (WRIT | MUT) != 0) << k;
            own.kp |= u64::from(e & KNOWN != 0) << k;
            own.mp |= u64::from(e & (MOD | MUT) != 0) << k;
        }
        if n.has_this
            && v[n.params[0].0 as usize] & MUT != 0
            && own.modes[0] == PassMode::Borrow
        {
            own.modes[0] = PassMode::BorrowMut;
        }
        if !n.quiet {
            let first = ncap + usize::from(n.has_this);
            let mut soft = vec![];
            for (k, &(l, _)) in n.params[first..].iter().enumerate() {
                let e = v[l as usize];
                let mut mutated = e & MUT != 0;
                let reas = e & REAS != 0;
                if mutated && reas {
                    mutated = self.before_rebind(n, l, &st, &of).unwrap_or(true);
                }
                let m = &mut own.modes[k + usize::from(n.has_this)];
                *m = match *m {
                    PassMode::Borrow | PassMode::BorrowMut if reas && !n.fixed => PassMode::Owned,
                    PassMode::Borrow if mutated => PassMode::BorrowMut,
                    m => m,
                };
                if *m == PassMode::Owned && reas && !mutated && e & MOVED == 0 {
                    soft.push(k);
                }
            }
            own.soft = soft;
        }
        let changed = own.modes != before.modes
            || own.caps != before.caps
            || own.lmut != before.lmut
            || [own.mp, own.wp, own.kp, own.mc, own.wc, own.kc]
                != [before.mp, before.wp, before.kp, before.mc, before.wc, before.kc];
        self.sums[d.0 as usize] = Some(own);
        self.states[ix] = st;
        changed
    }

    /// `evidence::modified_before_rebind`.
    fn before_rebind(
        &self,
        n: &Note,
        l: L,
        st: &[u8],
        of: &FxHashMap<L, (L, bool)>,
    ) -> Option<bool> {
        let at = n.rebind.iter().find(|r| r.0 == l)?.1;
        let mut muts: Vec<L> = (n.muts_at.iter()).filter(|m| m.1 <= at).map(|m| m.0).collect();
        for (s, m) in n.sites.iter().zip(st).filter(|(s, _)| s.at <= at) {
            let ev = match *m {
                INIT => &s.init,
                MUTB => &s.muts,
                _ => continue,
            };
            muts.extend(ev.iter().filter(|e| e.1 & MUT != 0).map(|e| e.0));
        }
        for (c, _) in n.made.iter().filter(|m| m.1 <= at) {
            if let (Some(cn), Some(s)) = (self.note(*c), &self.sums[c.0 as usize]) {
                let by = cn.caps.iter().zip(&s.caps).filter(|(_, m)| **m == PassMode::BorrowMut);
                muts.extend(by.map(|(c, _)| c.outer));
            }
        }
        Some(muts.into_iter().any(|m| {
            let mut x = m;
            for _ in 0..=of.len() {
                if x == l {
                    return true;
                }
                match of.get(&x) {
                    Some(&(r, _)) if r != x => x = r,
                    _ => return false,
                }
            }
            false
        }))
    }

    /// What the calls, sites and closures of `n` say with what is known now.
    fn evidence(&mut self, cx: &Ctx, n: &Note, v: &mut [u16], st: &[u8]) {
        let held: FxHashMap<L, DefId> = match n.held.is_empty() {
            true => FxHashMap::default(),
            false => {
                let mut held: FxHashMap<L, DefId> = n.held.iter().copied().collect();
                held.retain(|l, _| v[*l as usize] & ASG == 0);
                for (c, _) in &n.made {
                    if let (Some(cn), Some(s)) = (self.note(*c), &self.sums[c.0 as usize]) {
                        for (cap, m) in cn.caps.iter().zip(&s.caps) {
                            if *m != PassMode::Copy {
                                held.remove(&cap.outer);
                            }
                        }
                    }
                }
                held
            }
        };
        let which = |h: Held| match h {
            Held::No => None,
            Held::Is(c, lit) => Some((c, lit)),
            Held::Local(l) => held.get(&l).map(|&c| (c, false)),
        };
        let mut doubted = vec![false; n.sites.len()];
        for c in &n.calls {
            let writes_given = c.args.iter().any(|a| {
                let d = a.fnref.or_else(|| which(a.held).map(|x| x.0));
                d.is_some_and(|d| self.sum(cx, d).kp != 0)
            });
            let seen = match (&c.to, c.new) {
                (To::Fn(d), false) => self.sum(cx, *d).kp,
                _ => 0,
            };
            for (i, a) in c.args.iter().enumerate() {
                let doubt = !writes_given && !(i < 64 && seen & (1 << i) != 0);
                if let Some(s) = a.direct {
                    doubted[s as usize] |= doubt;
                }
                for &(l, f) in &a.below {
                    v[l as usize] |= f | if doubt { 0 } else { KNOWN };
                }
            }
            if let Some((callee, param)) = c.indirect {
                let known = which(callee).map(|x| x.0);
                let bits = known.map(|c| self.closure_changes(cx, c));
                let (writes, seen) = match known {
                    Some(c) => {
                        let s = self.sum(cx, c);
                        (s.wp, s.kp)
                    }
                    None => (0, 0),
                };
                let strong = bits.is_some() || !param;
                for (i, a) in c.args.iter().enumerate() {
                    if bits.is_some_and(|b| i >= 64 || b & (1 << i) == 0) || a.copy {
                        continue;
                    }
                    let given = match i >= 64 || writes & (1 << i) != 0 || !a.whole {
                        true => WRIT,
                        false => 0,
                    };
                    if strong {
                        let k = match i < 64 && seen & (1 << i) != 0 {
                            true => KNOWN,
                            false => 0,
                        };
                        for &l in &a.roots {
                            v[l as usize] |= DEEP | MOD | given | k;
                        }
                    }
                    if bits.is_none() {
                        if let Some(l) = a.weak {
                            v[l as usize] |= WEAK | given;
                        }
                    }
                }
            }
            if let Some(d) = c.def {
                let (bits, writes, seen) = {
                    let s = self.sum(cx, d);
                    (s.mp, s.wp, s.kp)
                };
                let (mut changing, mut writing) = (false, false);
                for (i, a) in c.args.iter().enumerate() {
                    if i < 64 && c.lent & (1 << i) != 0 {
                        continue;
                    }
                    if let Some((h, lit)) = which(a.held) {
                        let b = match lit {
                            true => self.sum(cx, h).mp,
                            false => self.closure_changes(cx, h),
                        };
                        changing |= b & c.elem != 0;
                        writing |= self.sum(cx, h).kp & c.elem != 0;
                    }
                }
                if changing {
                    for a in c.args.iter().filter(|a| which(a.held).is_none()) {
                        for &l in &a.eroots {
                            v[l as usize] |=
                                DEEP | WRIT | MOD | if writing { KNOWN } else { 0 };
                        }
                    }
                }
                for (i, a) in c.args.iter().enumerate().take(64) {
                    if bits & (1 << i) != 0 && !a.copy {
                        let mut f = MOD;
                        if !c.std {
                            f |= DEEP;
                        }
                        if writes & (1 << i) != 0 || !a.whole {
                            f |= WRIT;
                        }
                        if seen & (1 << i) != 0 {
                            f |= KNOWN;
                        }
                        for &l in &a.roots {
                            v[l as usize] |= f;
                        }
                    }
                    if let (true, false, Some(s)) = (a.is_local, c.std, a.direct) {
                        let site = &n.sites[s as usize];
                        let m = st[s as usize];
                        if m == MUTB || m == INIT && site.mode0 == UseMode::BorrowMut {
                            v[site.local.expect("a local") as usize] |= DEEP;
                        }
                    }
                }
            }
        }
        for ((s, m), doubt) in n.sites.iter().zip(st).zip(&doubted) {
            let ev = match *m {
                INIT => &s.init,
                MUTB => &s.muts,
                _ => continue,
            };
            for &(l, f) in ev {
                v[l as usize] |= f | if *doubt { 0 } else { KNOWN };
            }
        }
        for &(c, _) in &n.made {
            let (Some(cn), Some(s)) = (self.note(c), &self.sums[c.0 as usize]) else {
                continue;
            };
            for (i, (cap, m)) in cn.caps.iter().zip(&s.caps).enumerate() {
                let bit = |b: u64| i < 64 && b & (1 << i) != 0;
                let (written, changed) = (s.lmut[i], bit(s.mc));
                let mut f = 0;
                if *m == PassMode::BorrowMut && self.reassigns(c, cap.inner, 0) {
                    f |= REAS;
                }
                if i >= 64 || bit(s.wc) {
                    f |= WRIT;
                }
                if bit(s.kc) {
                    f |= KNOWN;
                }
                match m {
                    PassMode::BorrowMut => f |= MUT,
                    PassMode::Borrow => {
                        if changed {
                            f |= DEEP | MOD;
                        }
                        if written {
                            f |= WEAK;
                        }
                    }
                    PassMode::Owned if written || changed => f |= MOD,
                    _ => {}
                }
                v[cap.outer as usize] |= f;
            }
        }
    }

    fn any_kept(&self, cx: &Ctx) -> bool {
        self.fns.iter().zip(&self.notes).any(|(&d, n)| {
            if n.fnl.is_empty() {
                return false;
            }
            let b: Vec<L> = (self.borrowed(cx, d, n, true).into_iter())
                .filter(|l| n.fixed || !n.fnl.iter().any(|f| f.l == *l && f.param))
                .collect();
            !b.is_empty() && !self.exposed(d, n, &b, false).is_empty()
        })
    }

    fn reads(&self, n: &Note) -> Vec<DefId> {
        let mut r: Vec<DefId> = n.made.iter().map(|m| m.0).chain(n.refs.iter().copied()).collect();
        for c in &n.calls {
            match &c.to {
                To::Fn(d) | To::Slot(d, _) => r.push(*d),
                To::Getter(g, d) => {
                    r.extend(g);
                    r.push(*d);
                }
                _ => {}
            }
        }
        r.sort_unstable();
        r.dedup();
        r
    }

    fn fixpoint(
        &mut self,
        cx: &Ctx,
        reads: &[Vec<DefId>],
        dispatch: &super::mutation::Dispatch,
        from: Option<&FxHashSet<DefId>>,
    ) {
        let back = self.way == Way::TwoBack;
        let mut work = match self.way {
            Way::Shuffled => {
                let mut ix: Vec<usize> = (0..self.fns.len()).collect();
                ix.sort_by_key(|i| (*i as u32).wrapping_mul(2_654_435_769));
                let fns: Vec<DefId> = ix.iter().map(|&i| self.fns[i]).collect();
                let reads: Vec<Vec<DefId>> = ix.iter().map(|&i| reads[i].clone()).collect();
                super::worklist::Worklist::from_reads(&fns, &reads, dispatch, from, back)
            }
            _ => super::worklist::Worklist::from_reads(&self.fns, reads, dispatch, from, back),
        };
        let mut forced = vec![];
        while let Some(d) = work.next_body() {
            let changed = self.eval(cx, d, &mut forced);
            forced.drain(..).for_each(|r| work.changed(r));
            if changed {
                work.visited_changed(d);
            }
            while let Some((g, _)) = work.next_join() {
                for m in self.join(cx, dispatch, g) {
                    work.changed(m);
                }
            }
        }
    }

    /// `infer::settle`.
    fn settle(
        &mut self,
        cx: &mut Ctx,
        reads: &[Vec<DefId>],
        dispatch: &super::mutation::Dispatch,
        from: Option<&FxHashSet<DefId>>,
    ) {
        if self.way.two() {
            self.moves_only = true;
            self.fixpoint(cx, reads, dispatch, from);
            self.moves_only = false;
        }
        // The second half looks at every body.
        let from = from.filter(|_| !self.way.two());
        self.fixpoint(cx, reads, dispatch, from);
        while cx.units_stage == crate::units::Stage::App && broken() != "std" {
            let up = self.raise(cx);
            if up.is_empty() {
                return;
            }
            let again: FxHashSet<DefId> = (self.fns.iter().zip(reads))
                .filter(|(_, r)| r.iter().any(|d| up.contains(d)))
                .map(|(d, _)| *d)
                .collect();
            self.fixpoint(cx, reads, dispatch, Some(&again));
        }
    }

    /// `std_callers::StdCallers::raise`, over std's notes.
    fn raise(&mut self, cx: &mut Ctx) -> FxHashSet<DefId> {
        let mut work = vec![];
        for (i, s) in self.sums.iter().enumerate() {
            let d = DefId(i as u32);
            let (Some(s), true) = (s, cx.is_frozen(d)) else { continue };
            if s.modes != patch::modes_of(cx, d) && self.seen.get(&d) != Some(&s.modes) {
                self.seen.insert(d, s.modes.clone());
                work.push(d);
            }
        }
        for (&(i, k), m) in &self.slots {
            if cx.is_frozen(i) && self.seen_slots.get(&(i, k)) != Some(m) {
                let (this, params) = cx.slot_modes(i, k as usize).unwrap_or_default();
                let first = if this { PassMode::BorrowMut } else { PassMode::Borrow };
                let was: Vec<PassMode> = std::iter::once(first).chain(params).collect();
                if was != *m {
                    self.seen_slots.insert((i, k), m.clone());
                    work.push(i);
                }
            }
        }
        work.sort_unstable();
        work.dedup();
        let mut out = FxHashSet::default();
        if work.is_empty() {
            return out;
        }
        if self.added.is_none() {
            crate::body::lazy_std::prepare_walk(cx);
            self.added = Some(super::std_callers::added(cx));
        }
        while let Some(d) = work.pop() {
            for c in super::std_callers::callers_in_std(cx, self.added.as_ref(), d) {
                let i = cx.fn_info(c);
                if i.kind == FnKind::Closure || i.is_async || i.is_generator {
                    continue;
                }
                if self.note(c).is_none() {
                    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else { continue };
                    let mut f = f.clone();
                    let disposes = super::exclusive::Disposes::default();
                    let (n, _) = make(cx, c, &mut f, &disposes, false);
                    self.at[c.0 as usize] = self.notes.len() as u32;
                    self.flips.push(vec![false; n.matches.iter().map(|m| m.binds.len()).sum()]);
                    self.states.push(vec![INIT; n.sites.len()]);
                    self.notes.push(n);
                    self.raised += 1;
                }
                let mut old = self.sum(cx, c).clone();
                self.eval(cx, c, &mut vec![]);
                let new = self.sum(cx, c).modes.clone();
                let mut more = false;
                for (o, n) in old.modes.iter_mut().zip(new) {
                    if *o == PassMode::Borrow && n == PassMode::BorrowMut {
                        *o = n;
                        more = true;
                    }
                }
                self.seen.insert(c, old.modes.clone());
                self.sums[c.0 as usize] = Some(old);
                if more {
                    out.insert(c);
                    work.push(c);
                }
            }
        }
        out
    }

    fn join(&mut self, cx: &Ctx, dispatch: &super::mutation::Dispatch, g: usize) -> Vec<DefId> {
        let methods = dispatch.members(g);
        let up = |to: &mut [PassMode], from: &[PassMode]| {
            let mut c = false;
            for (m, o) in to.iter_mut().zip(from) {
                if *m == PassMode::Borrow && *o == PassMode::BorrowMut {
                    *m = PassMode::BorrowMut;
                    c = true;
                }
            }
            c
        };
        let mut out = vec![];
        match dispatch.slot_of(g) {
            None => {
                let mut j = self.sum(cx, methods[0]).modes.clone();
                for &m in methods {
                    up(&mut j, &self.sum(cx, m).modes);
                }
                for &m in methods {
                    if up(&mut self.sum(cx, m).modes, &j) {
                        out.push(m);
                    }
                }
            }
            Some((iface, slot)) => {
                let mut j = self.slot(cx, iface, slot as u32).clone();
                let mut c = false;
                for &m in methods {
                    let mut own = self.sum(cx, m).modes.clone();
                    if cx.fn_info(m).kind == FnKind::Closure {
                        own.insert(0, PassMode::Borrow);
                    }
                    c |= up(&mut j, &own);
                }
                if c {
                    *self.slot(cx, iface, slot as u32) = j;
                    out.push(iface);
                }
            }
        }
        out
    }
}

fn moved(s: &Site) -> u8 {
    match s.copy {
        true => COPY,
        false => MOVE,
    }
}

fn borrow(n: &Note, a: &Arg, st: &mut [u8]) {
    if let Some(s) = a.direct {
        if n.sites[s as usize].can_mut && st[s as usize] == INIT {
            st[s as usize] = MUTB;
        }
    }
}

fn vec_bytes<T>(v: &[T]) -> usize {
    std::mem::size_of_val(v)
}

/// What a note takes as laid out here.
fn bytes(n: &Note) -> usize {
    let mut b = std::mem::size_of::<Note>();
    b += vec_bytes(&n.params) + vec_bytes(&n.caps) + vec_bytes(&n.ev) + vec_bytes(&n.muts_at);
    b += vec_bytes(&n.raw_moves) + vec_bytes(&n.copies) + vec_bytes(&n.sites);
    b += vec_bytes(&n.calls) + vec_bytes(&n.made) + vec_bytes(&n.refs) + vec_bytes(&n.escapes);
    b += vec_bytes(&n.shaped) + vec_bytes(&n.matches) + vec_bytes(&n.loops) + vec_bytes(&n.edges);
    b += vec_bytes(&n.rebind) + vec_bytes(&n.cursor) + vec_bytes(&n.fnl) + vec_bytes(&n.held);
    for s in &n.sites {
        b += vec_bytes(&s.muts) + vec_bytes(&s.init);
    }
    for m in &n.matches {
        b += vec_bytes(&m.binds);
    }
    for c in &n.calls {
        b += vec_bytes(&c.args);
        for a in &c.args {
            b += vec_bytes(&a.moves) + vec_bytes(&a.move_esc) + vec_bytes(&a.made);
            b += vec_bytes(&a.roots) + vec_bytes(&a.eroots) + vec_bytes(&a.below);
        }
    }
    b
}

/// A part left out on purpose (`VELT_NOTES_BREAK`), to see the comparison red.
fn broken() -> String {
    std::env::var("VELT_NOTES_BREAK").unwrap_or_default()
}

thread_local! {
    static SPENT: std::cell::RefCell<[f64; 5]> = Default::default();
}

/// Where today's inference spends its time: the graph, `patch_calls`, `infer_body` (of it the
/// evidence, 4), the finish.
pub(super) fn spent(k: usize, from: Instant) {
    SPENT.with(|s| s.borrow_mut()[k] += from.elapsed().as_secs_f64() * 1000.0);
}

thread_local! {
    static EARLY: std::cell::RefCell<FxHashMap<DefId, String>> = Default::default();
}

/// The notes made before any pass changed a body, to hold against those made later.
pub(crate) fn early(cx: &mut Ctx) {
    if !on() || std::env::var_os("VELT_NOTES_TIME").is_some() {
        return;
    }
    let disposes = super::exclusive::Disposes::default();
    let mut out = FxHashMap::default();
    for d in cx.unit_fns() {
        with_body(cx, d, |cx, f| {
            let (n, _) = make(cx, d, f, &disposes, false);
            out.insert(d, format!("{n:?}"));
            false
        });
    }
    EARLY.with(|e| *e.borrow_mut() = out);
}

pub(super) fn on() -> bool {
    std::env::var_os("VELT_NOTES").is_some()
}

/// The records and the sum, before `infer_modes` looks at a body.
pub(super) fn run(
    cx: &mut Ctx,
    fns: &[DefId],
    dispatch: &super::mutation::Dispatch,
    way: Way,
) -> Trial {
    let want = std::env::var_os("VELT_NOTES_TIME").is_none();
    let thin = is_lean();
    let want = want && !thin;
    let disposes = super::exclusive::Disposes::default();
    let t0 = Instant::now();
    let n = cx.defs.len();
    let mut t = Trial {
        fns: fns.to_vec(),
        notes: Vec::with_capacity(fns.len()),
        at: vec![u32::MAX; n],
        ptrs: vec![],
        sums: vec![None; n],
        slots: FxHashMap::default(),
        flips: vec![],
        states: vec![],
        on: cx.kept_fns.on,
        forced: cx.kept_fns.forced.iter().map(|(d, l)| (*d, l.0)).collect(),
        parents: FxHashMap::default(),
        evals: 0,
        way,
        times: [0.0; 4],
        bytes: 0,
        seen: FxHashMap::default(),
        seen_slots: FxHashMap::default(),
        added: None,
        moves_only: false,
        raised: 0,
        late: vec![],
        packed: 0,
    };
    for &d in fns {
        with_body(cx, d, |cx, f| {
            let (n, p) = make(cx, d, f, &disposes, want);
            let mut n = n;
            if thin {
                lean(&mut n);
            }
            t.at[d.0 as usize] = t.notes.len() as u32;
            t.notes.push(n);
            t.ptrs.push(p);
            false
        });
    }
    if want {
        EARLY.with(|e| {
            let e = e.take();
            for (d, n) in t.fns.iter().zip(&t.notes) {
                let now = format!("{n:?}");
                match e.get(d) {
                    Some(x) if *x == now => {}
                    Some(_) => t.late.push(cx.fn_info(*d).name.clone()),
                    None if way != Way::Today => {}
                    None => t.late.push(format!("new {}", cx.fn_info(*d).name)),
                }
            }
        });
    }
    t.fns.retain(|d| t.at[d.0 as usize] != u32::MAX);
    let t1 = Instant::now();
    for (&d, n) in t.fns.iter().zip(&t.notes) {
        t.sums[d.0 as usize] = Some(first_sum(cx, d));
        t.flips.push(vec![false; n.matches.iter().map(|m| m.binds.len()).sum()]);
        t.states.push(vec![INIT; n.sites.len()]);
        t.parents.extend(n.made.iter().map(|m| (m.0, d)));
    }
    let reads: Vec<Vec<DefId>> = t.notes.iter().map(|n| t.reads(n)).collect();
    let t2 = Instant::now();
    t.settle(cx, &reads, dispatch, None);
    if broken() != "kept" && t.any_kept(cx) || kept_fns::settlers_wait(cx) {
        t.on = true;
        let ruled: FxHashSet<DefId> =
            (t.fns.iter().zip(&t.notes)).filter(|(_, n)| n.ruled).map(|(d, _)| *d).collect();
        t.settle(cx, &reads, dispatch, Some(&ruled));
    }
    // Functions used as values take `BorrowMut` back (`finish::demote_fn_values`).
    let values: Vec<DefId> = cx.fn_values.iter().map(|(d, ..)| *d).collect();
    for d in values.into_iter().filter(|_| broken() != "demote") {
        let skip = usize::from(cx.fn_info(d).this.is_some());
        let s = t.sum(cx, d);
        for (k, m) in s.modes.iter_mut().enumerate().skip(skip) {
            if *m == PassMode::BorrowMut {
                *m = PassMode::Borrow;
                if let Some(l) = s.lmut.get_mut(k) {
                    *l = true;
                }
            }
        }
    }
    let t3 = Instant::now();
    let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
    t.times = [ms(t0, t1), ms(t1, t2), ms(t2, t3), 0.0];
    t.bytes = t.notes.iter().map(bytes).sum();
    t.packed = t.notes.iter().map(packed).sum();
    t
}

fn mode_of(s: &Site, m: u8) -> UseMode {
    match m {
        INIT => s.mode0,
        MUTB => UseMode::BorrowMut,
        MOVE => UseMode::Move,
        _ => UseMode::Copy,
    }
}

/// After `infer_modes`: what came out otherwise.
pub(super) fn compare(cx: &mut Ctx, mut t: Trial, today: f64) {

    use std::io::Write;
    let mut kinds: FxHashMap<&'static str, (usize, Vec<String>)> = FxHashMap::default();
    let mut same = 0;
    let mut params = 0usize;
    let mut note = |k: &'static str, s: String| {
        let e = kinds.entry(k).or_default();
        e.0 += 1;
        if e.1.len() < 3 {
            e.1.push(s);
        }
    };
    let fns = t.fns.clone();
    for (ix, &d) in fns.iter().enumerate() {
        let now = first_sum(cx, d);
        let got = t.sums[d.0 as usize].clone().expect("a sum");
        params += now.modes.len() + now.caps.len();
        let name = &cx.fn_info(d).name;
        let mut ok = true;
        let mut diff = |k: &'static str, a: String, b: String| {
            if a != b {
                ok = false;
                note(k, format!("{name}: today {a} notes {b}"));
            }
        };
        diff("mode", format!("{:?}", now.modes), format!("{:?}", got.modes));
        diff("capture", format!("{:?}", now.caps), format!("{:?}", got.caps));
        diff("escaping", now.esc.to_string(), got.esc.to_string());
        diff("mutable", format!("{:?}", now.lmut), format!("{:?}", got.lmut));
        diff("modified", format!("{:b} {:b}", now.mp, now.mc), format!("{:b} {:b}", got.mp, got.mc));
        diff("written", format!("{:b} {:b}", now.wp, now.wc), format!("{:b} {:b}", got.wp, got.wc));
        diff("known", format!("{:b} {:b}", now.kp, now.kc), format!("{:b} {:b}", got.kp, got.kc));
        diff("soft", format!("{:?}", now.soft), format!("{:?}", got.soft));
        let n = &t.notes[ix];
        if t.ptrs[ix].sites.is_empty() && t.ptrs[ix].binds.is_empty() {
            same += usize::from(ok);
            continue;
        }
        for ((s, m), p) in n.sites.iter().zip(&t.states[ix]).zip(&t.ptrs[ix].sites) {
            // The body's vectors and boxes stay where they are while its modes are inferred.
            let e = unsafe { &**p };
            let is = current_mode(e);
            let line = format!("{:?}@{}", s.local, e.span.lo);
            diff(
                "use",
                format!("{is:?} {line}"),
                format!("{:?} {line}", Some(mode_of(s, *m))),
            );
        }
        let firsts = n.matches.iter().flat_map(|m| &m.binds);
        for ((b, flip), (_, p)) in firsts.zip(&t.flips[ix]).zip(&t.ptrs[ix].binds) {
            let p = unsafe { &**p };
            let m = if *flip { UseMode::Move } else { b.1 };
            if let PatKind::Binding(l, is) = &p.kind {
                diff("binding", format!("{is:?} {l:?}"), format!("{m:?} {l:?}"));
            }
        }
        same += usize::from(ok);
    }
    let slots: Vec<_> = t.slots.keys().copied().collect();
    for (i, s) in slots {
        let mine = t.slots[&(i, s)].clone();
        t.slots.remove(&(i, s));
        let now = t.slot(cx, i, s).clone();
        if now != mine {
            note("slot", format!("{i:?} {s}: today {now:?} notes {mine:?}"));
        }
    }
    // std's functions as the program raised them.
    for i in 0..t.sums.len() {
        let d = DefId(i as u32);
        let (Some(s), true) = (&t.sums[i], cx.is_frozen(d)) else { continue };
        let now = patch::modes_of(cx, d);
        if now != s.modes {
            note("std", format!("{}: today {now:?} notes {:?}", cx.fn_info(d).name, s.modes));
        }
    }
    let missed = (cx.unit_sums.raised.fns.keys()).filter(|d| t.sums[d.0 as usize].is_none()).count();
    if missed > 0 {
        note("std missed", format!("{missed}"));
    }
    for l in std::mem::take(&mut t.late) {
        note("late", l);
    }
    if t.on != cx.kept_fns.on {
        note("kept rules", format!("today {} notes {}", cx.kept_fns.on, t.on));
    }
    let forced: FxHashSet<(DefId, L)> = cx.kept_fns.forced.iter().map(|(d, l)| (*d, l.0)).collect();
    if forced != t.forced {
        note("forced", format!("today {} notes {}", forced.len(), t.forced.len()));
    }
    let who = std::env::args().filter(|a| a.ends_with(".velt")).last().unwrap_or_default();
    let mut h = 0u64;
    for s in t.sums.iter().flatten() {
        for b in format!("{s:?}").bytes() {
            h = h.rotate_left(5).wrapping_mul(0x517c_c1b7_2722_0a95) ^ u64::from(b);
        }
    }
    let mut out = format!(
        "{} {} same {same} params {params} evals {} kept {} make {:.2} graph {:.2} sum {:.2} today {today:.2} ({}) bytes {} packed {} raised {}/{} hash {h:x} errors {} {:?} {who}\n",
        t.way.name(),
        fns.len(),
        t.evals,
        t.on,
        t.times[0],
        t.times[1],
        t.times[2],
        SPENT.with(|s| {
            let s = s.take();
            format!("graph {:.0} patch {:.0} infer {:.0} evidence {:.0} finish {:.0}", s[0], s[1], s[2], s[4], s[3])
        }),
        t.bytes,
        t.packed,
        t.raised,
        cx.unit_sums.raised.fns.len(),
        cx.diags.len(),
        cx.units_stage,
    );
    let mut ks: Vec<_> = kinds.into_iter().collect();
    ks.sort();
    for (k, (n, ex)) in ks {
        for e in ex {
            out += &format!("{} {k} {n} {e}\n", format!("DIFF-{}", t.way.name()));
        }
    }
    let path = std::env::var_os("VELT_NOTES").expect("VELT_NOTES");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(out.as_bytes());
    }
}
