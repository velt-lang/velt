//! Error-set variables of function types written without `throws` (`fn_types`,
//! https://veltlang.com/docs/reference/errors/ "Dynamic calls"; hir_encodings.md "Deferred
//! types", `TyOp::ErrSite`).
//!
//! Each site's function type is interned once, during collection, with a variable as its error
//! type (`TyOp::ErrSite`), so signatures, fields, interface members and the derived tables never
//! change. While bodies are checked, sema records constraints only:
//! - a closure created for a site's type throws into that site (its own errors ⊆ the variable);
//! - a value of one site's type stored as another's: the two are one set (unified);
//! - a function value with a known error type stored as a site's: the site's set is that one;
//! - a call through a site's value throws the variable, so the error types of the functions
//!   calling through it contain it, and a closure stored into another site carries it on.
//!
//! - types compared where values pass both ways (a method's signature and the one it
//!   implements or overrides, operands of `===`) are one type but for their variables, which
//!   then are one set ([`Ctx::same_ty`]).
//!
//! After inference the sets are solved (a fixpoint over the variables), the functions' error
//! types are replaced by their solved forms, and every type is replaced by its solved form
//! before lowering (`crate::readonly::erase`). The constructs that need a solved set while
//! bodies are checked assume a set for the variables they meet: a `catch` variable's type the
//! set known so far (`var_known`), a value typed by variables (a rejection reason) and an
//! `instanceof` test of one an empty set when nothing is known (else the program is checked
//! again), a `finally` block of a generator and a value converted as its type written without
//! variables an empty set. When an assumption does not hold, or a function value's error type
//! differs from the site's set it was stored as, the program is checked again with the solved
//! sets written in, as before (`FnSites::fallback`). A diagnostic shows a variable as nothing,
//! which a check without variables shows only while its set is empty: when the check reports
//! anything (an error or a warning, also from the passes after the rounds) and some set is not
//! empty, the program is checked again (`Ctx::checked_again`), without any variable when it has
//! errors (`FnSites::doubted`), else with the solved sets written in, and that check's
//! diagnostics are the program's.
//!
//! The comparisons see the variables in the fields of a non-generic anonymous object type
//! (`{ print: (d: Doc) => string }`): its plain form is the object type of its fields' plain
//! types, and after solving it is the first def of its solved shape (`solved_anon_twins`). A
//! generic one (`T & { $set: (v: T) => void }`) keeps its def, since deferred types over it are
//! reduced only for the instances sema saw; a mismatch where its fields hold a variable is an
//! error, which a check without variables then decides.

use rustc_hash::FxHashMap;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind, TyOp};

/// The constraints on the variables of one check.
#[derive(Clone, Default)]
pub(crate) struct VarSets {
    /// Union-find parent of each variable (by `TyOp::ErrSite` number).
    parent: Vec<u32>,
    /// The error types stored into each variable (its representative's entry counts).
    pub(super) members: Vec<Vec<TyId>>,
    /// Variables each one contains (`i ⊇ j`).
    pub(super) edges: Vec<Vec<u32>>,
    /// What the checked closures created for each one's site throw, found so far: members
    /// and variables (`var_known`, which `throws::checks` adds once inference is done).
    pub(super) closures: Vec<(Vec<TyId>, Vec<u32>)>,
    /// The sets a check assumed variables have (a `catch` variable's type): empty, or what was
    /// known when it was checked (`var_known`).
    pub(super) assumed: Vec<(u32, TyId)>,
    /// A function value of a known error type stored as a site's, or a promise or a rejected
    /// value retyped as one with a variable (`promise_vars`): the set must be that type.
    pub(super) exact: Vec<(u32, TyId)>,
    /// Error types with variables a value passed between both ways, of the same written
    /// members, that the variables' sets can't make one type alone (`V | W` and `never`, or
    /// `X`): their solved forms must be equal (`Ctx::unify_parts`).
    pub(super) joins: Vec<(TyId, TyId)>,
    /// `t` with every variable replaced by `never` (the type as written).
    plain: FxHashMap<TyId, TyId>,
    /// The earliest type id each plain or solved type stands for: the id it would have in a
    /// check without variables, as far as the order goes (`Ctx::solved_union`).
    first: FxHashMap<TyId, u32>,
    /// The anonymous object defs made for the plain forms of others (`Ctx::plain_anon`).
    plain_defs: rustc_hash::FxHashSet<crate::hir::DefId>,
    /// Memo of `mentions_err_var`.
    mentions: FxHashMap<TyId, bool>,
    /// Something the variables can't express was met: check again with the solved sets.
    pub unsupported: bool,
}

impl VarSets {
    /// `p` is the plain or solved form of `t`.
    fn note_first(&mut self, p: TyId, t: TyId) {
        let k = self.order_key(p).min(self.order_key(t));
        self.first.insert(p, k);
    }

    /// Where `t` sorts among a union's members: the id of the type it is without variables
    /// when that is known, else its own (`Ctx::solved_union`).
    pub(crate) fn order_key(&self, t: TyId) -> u32 {
        self.first.get(&t).copied().unwrap_or(t.0)
    }

    /// `t`, a site's type with a variable, is `plain` as written.
    pub(super) fn note_written(&mut self, t: TyId, plain: TyId) {
        self.first.insert(t, plain.0);
    }

    pub(super) fn ensure(&mut self, v: u32) {
        while self.parent.len() <= v as usize {
            let n = self.parent.len() as u32;
            self.parent.push(n);
            self.members.push(vec![]);
            self.edges.push(vec![]);
            self.closures.push(Default::default());
        }
    }

    pub(super) fn find(&mut self, v: u32) -> u32 {
        self.ensure(v);
        let mut r = v;
        while self.parent[r as usize] != r {
            r = self.parent[r as usize];
        }
        let mut c = v;
        while self.parent[c as usize] != r {
            let n = self.parent[c as usize];
            self.parent[c as usize] = r;
            c = n;
        }
        r
    }

    pub(super) fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        self.parent[b as usize] = a;
        let ms = std::mem::take(&mut self.members[b as usize]);
        self.members[a as usize].extend(ms);
        let es = std::mem::take(&mut self.edges[b as usize]);
        self.edges[a as usize].extend(es);
        super::var_known::merge_closures(&mut self.closures, a, b);
    }
}

impl Ctx<'_> {
    /// The variable `t` is (`TyOp::ErrSite`), if it is one.
    pub(crate) fn err_var(&self, t: TyId) -> Option<u32> {
        match self.ty.kind(t) {
            TyKind::Op(TyOp::ErrSite(n), _) => Some(*n),
            _ => None,
        }
    }

    /// Is `t` an error-set variable?
    pub(crate) fn is_err_var(&self, t: TyId) -> bool {
        self.err_var(t).is_some()
    }

    /// Does `t` mention an error-set variable (also as a member of a union in it)?
    pub(crate) fn mentions_err_var(&mut self, t: TyId) -> bool {
        if self.fn_sites.vars.is_empty() {
            return false;
        }
        if let Some(&m) = self.fn_sites.var_sets.mentions.get(&t) {
            return m;
        }
        // Cycles (recursive types) count as not mentioning one while they are visited.
        self.fn_sites.var_sets.mentions.insert(t, false);
        let m = match self.ty.kind(t).clone() {
            TyKind::Op(TyOp::ErrSite(_), _) => true,
            k => {
                let mut parts = crate::types::children(&k);
                if self.union_def(t).is_some() {
                    parts.extend(self.union_members(t).unwrap_or_default());
                }
                if let Some((fixed, rest)) = self.ty.array_rest_of(t) {
                    parts.extend(fixed);
                    parts.push(*rest);
                }
                // The fields of an anonymous object type are part of the type.
                if let Some((d, _)) = self.anon_of(t) {
                    parts.extend(self.anon_field_tys(d));
                }
                parts.into_iter().any(|p| self.mentions_err_var(p))
            }
        };
        self.fn_sites.var_sets.mentions.insert(t, m);
        m
    }

    /// `t` with every variable replaced by `never`: the type as written.
    pub(crate) fn plain_type(&mut self, t: TyId) -> TyId {
        if let Some(&p) = self.fn_sites.var_sets.plain.get(&t) {
            return p;
        }
        let p = if self.err_var(t).is_some() {
            self.ty.never
        } else if !self.mentions_err_var(t) {
            t
        } else if let Some(r) = self.map_array_rest(t, &mut |cx, x| cx.plain_type(x)) {
            r
        } else if let Some(r) = self.map_kept_union(t, &mut |cx, x| cx.plain_type(x)) {
            r
        } else if let Some(orig) = self.union_members(t) {
            let ms: Vec<TyId> = orig.iter().map(|m| self.plain_type(*m)).collect();
            self.solved_union(&orig, &ms)
        } else if let Some((d, args)) = self.anon_of(t) {
            self.plain_anon(d, &args)
        } else {
            let k = self.ty.kind(t).clone();
            let k = crate::types::map_children(&k, &mut |x| self.plain_type(x));
            let out = self.ty.intern(k);
            self.ty.keep_readonly(t, out)
        };
        self.fn_sites.var_sets.plain.insert(t, p);
        self.fn_sites.var_sets.note_first(p, t);
        p
    }

    /// In the app's stage of a check by units, what this round's seeds give std trap variable
    /// `v`'s site: std's unit keeps the variables its traps had in std's check, where a
    /// whole-program check's later rounds resolve the traps' types from their seeds.
    fn seeded_trap(&mut self, v: u32) -> Option<TyId> {
        if self.units_stage != crate::units::Stage::App || !self.fn_sites.trap_vars.contains(&v) {
            return None;
        }
        let span = *self.fn_sites.vars.get(v as usize)?;
        let members = self.fn_sites.seeds.sites.get(&span)?.clone();
        let ms: Vec<TyId> = members.iter().filter_map(|p| self.unport(p)).collect();
        self.error_union(&ms)
    }

    /// `t` as a value of it is converted as written (`coerce_as_written`): [`Self::plain_type`],
    /// but in the app's stage of a check by units std's trap variables are what this round's
    /// seeds give their sites, as a whole-program check has the trap's error in the type there.
    /// Not cached: it depends on the round's seeds.
    pub(crate) fn plain_seeded(&mut self, t: TyId) -> TyId {
        if self.units_stage != crate::units::Stage::App {
            return self.plain_type(t);
        }
        if let Some(v) = self.err_var(t) {
            return self.seeded_trap(v).unwrap_or(self.ty.never);
        }
        if !self.mentions_err_var(t) {
            return t;
        }
        if let Some(r) = self.map_array_rest(t, &mut |cx, x| cx.plain_seeded(x)) {
            return r;
        }
        if let Some(r) = self.map_kept_union(t, &mut |cx, x| cx.plain_seeded(x)) {
            return r;
        }
        if let Some(orig) = self.union_members(t) {
            let ms: Vec<TyId> = orig.iter().map(|m| self.plain_seeded(*m)).collect();
            return self.solved_union(&orig, &ms);
        }
        if self.anon_of(t).is_some() {
            return self.plain_type(t);
        }
        let k = self.ty.kind(t).clone();
        let k = crate::types::map_children(&k, &mut |x| self.plain_seeded(x));
        let out = self.ty.intern(k);
        self.ty.keep_readonly(t, out)
    }

    /// `t`'s anonymous object def and type arguments, when it is an anonymous object type whose
    /// fields the comparisons see ([`Ctx::seen_anon`]).
    fn anon_of(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.ty.kind(t) {
            TyKind::Adt(d, args) => self.seen_anon(*d).map(|()| (*d, args.clone())),
            _ => None,
        }
    }

    /// Is `d` an anonymous object def whose fields' variables the comparisons see: one that
    /// is not generic and does not reach itself? After solving, such a def is the def of its
    /// solved shape ([`Ctx::solved_anon_twins`]). A generic one (`T & { $set: (v: T) => void
    /// }`) is not: deferred types over it are reduced for the instances sema saw, so it keeps
    /// its def, and a mismatch it may cause is an error, which a check without variables then
    /// decides.
    pub(super) fn seen_anon(&self, d: DefId) -> Option<()> {
        let a = self.adt(d)?;
        (a.kind == AdtKind::Anon && a.generics.names.is_empty() && !self.reaches_itself(d))
            .then_some(())
    }

    /// Anonymous object type `d<args>` as written: the object type of its fields' plain
    /// types (the def a literal of that shape has).
    fn plain_anon(&mut self, d: DefId, args: &[TyId]) -> TyId {
        let Some(a) = self.adt(d) else {
            return self.ty.intern(TyKind::Adt(d, args.to_vec()));
        };
        let module = a.module;
        let fields: Vec<ShapeField> = a.fields.iter().map(crate::anon::shape_field).collect();
        let fields: Vec<ShapeField> = (fields.into_iter())
            .map(|f| ShapeField {
                ty: self.plain_type(f.ty),
                ..f
            })
            .collect();
        let before = self.info.len();
        let (d2, params) = self.anon_def_with(&fields, module);
        if self.info.len() > before {
            self.fn_sites.var_sets.plain_defs.insert(d2);
        }
        let args: Vec<TyId> = args.iter().map(|a| self.plain_type(*a)).collect();
        let args2: Vec<TyId> = params.iter().map(|p| self.subst(*p, &args)).collect();
        self.ty.intern(TyKind::Adt(d2, args2))
    }

    /// The anonymous object defs to replace by another def of their solved shape, each with
    /// that def (which `crate::readonly::erase` puts in its place): the first def of the shape,
    /// the one a check without variables has (the plain forms the comparisons made come
    /// later). A def is replaced when it or that first def holds variables, or when it was
    /// made for a plain form: values of those types were stored as each other's unconverted.
    pub(crate) fn solved_anon_twins(&mut self) -> Vec<(DefId, DefId)> {
        let mut out = vec![];
        if self.fn_sites.vars.is_empty() {
            return out;
        }
        // Each def's shape, solved, and whether its fields hold variables.
        let mut shapes: Vec<(DefId, Vec<ShapeField>, bool)> = vec![];
        // The types of the modules the program has (`lazy_std::defs_of`: by units, std's unit
        // holds every module, and reading a definition decodes it).
        for i in crate::body::lazy_std::defs_of(self, crate::units::kind::ADT) {
            let d = DefId(i as u32);
            if self.seen_anon(d).is_none() {
                continue;
            }
            let Some(a) = self.adt(d) else {
                continue;
            };
            let fields: Vec<ShapeField> = a.fields.iter().map(crate::anon::shape_field).collect();
            let holds = fields.iter().any(|f| self.mentions_err_var(f.ty));
            let shape: Vec<ShapeField> = (fields.into_iter())
                .map(|f| ShapeField {
                    ty: if holds { self.solved_type(f.ty) } else { f.ty },
                    ..f
                })
                .collect();
            shapes.push((d, shape, holds));
        }
        let mut first: FxHashMap<&[ShapeField], (DefId, bool)> = FxHashMap::default();
        for (d, shape, holds) in &shapes {
            let (twin, twin_holds) = *first.entry(shape).or_insert((*d, *holds));
            let plain = self.fn_sites.var_sets.plain_defs.contains(d);
            if twin != *d && (*holds || twin_holds || plain) {
                out.push((*d, twin));
            }
        }
        out
    }

    /// A value of type `from` used as a `to`: equal but for their variables. Records that the
    /// variables they hold in the same place are one set (or that a variable is the error
    /// type a function value has); false when they differ otherwise.
    pub(crate) fn unify_err_vars(&mut self, from: TyId, to: TyId) -> bool {
        if from == to || !(self.mentions_err_var(from) || self.mentions_err_var(to)) {
            return false;
        }
        if self.plain_type(from) != self.plain_type(to) {
            return false;
        }
        self.unify_parts(from, to, 0);
        true
    }

    /// Are `a` and `b` one type, or one but for their error-set variables (which become one
    /// set, [`unify_err_vars`](Self::unify_err_vars))? For types a value passes between both
    /// ways (a method's signature and the one it implements or overrides, operands compared).
    pub(crate) fn same_ty(&mut self, a: TyId, b: TyId) -> bool {
        if a == b {
            return true;
        }
        // `T | void` is `T | undefined` here: signatures compare as the values they hold
        // (`Types::void_union`, #4986).
        let (a, b) = self.ty.voids_apart(a, b).unwrap_or((a, b));
        if a == b || !self.fn_sites.use_vars {
            return a == b;
        }
        self.unify_err_vars(a, b)
    }

    /// Are `a` and `b` pairwise equal but for their variables? Then they are unified.
    pub(crate) fn unify_err_var_lists(&mut self, a: &[TyId], b: &[TyId]) -> bool {
        if !self.fn_sites.use_vars || a.len() != b.len() {
            return false;
        }
        let pairs: Vec<(TyId, TyId)> = a.iter().copied().zip(b.iter().copied()).collect();
        let mut vars = false;
        for &(x, y) in &pairs {
            vars |= x != y && (self.mentions_err_var(x) || self.mentions_err_var(y));
            if self.plain_type(x) != self.plain_type(y) {
                return false;
            }
        }
        if !vars {
            return false;
        }
        for (x, y) in pairs {
            self.unify_parts(x, y, 0);
        }
        true
    }

    /// [`same_ty`](Self::same_ty) for each pair (all of them unified).
    pub(crate) fn same_tys(&mut self, a: &[TyId], b: &[TyId]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .fold(true, |ok, (x, y)| self.same_ty(*x, *y) && ok)
    }

    pub(super) fn unify_parts(&mut self, a: TyId, b: TyId, depth: u32) {
        if a == b || depth > 32 {
            return;
        }
        match (self.err_var(a), self.err_var(b)) {
            (Some(x), Some(y)) => return self.fn_sites.var_sets.union(x, y),
            (Some(x), None) | (None, Some(x)) => {
                let other = if self.err_var(a).is_some() { b } else { a };
                self.fn_sites.var_sets.ensure(x);
                self.fn_sites.var_sets.exact.push((x, other));
                return;
            }
            (None, None) => {}
        }
        // Error types are compared as sets. Two unions of the same written members with one
        // variable each (`IoError | V` and `IoError | W`: a `() => Promise<string, IoError>`
        // site's rejection with the site's variable, stored as another such site's) are one
        // type when the variables are one set, as two variables alone are (#3893). Any other
        // pair with variables and the same written members (a `then` callback calling two
        // function values, `V | W` where `never` is written; two such unions) is one type when
        // the solved sets make the two equal, checked after solving (`VarSets::joins`, #3925);
        // when they don't, the program is checked again with the solved sets.
        if self.union_members(a).is_some() || self.union_members(b).is_some() {
            let va: Vec<u32> = self.vars_of(a);
            let vb: Vec<u32> = self.vars_of(b);
            if va.is_empty() && vb.is_empty() {
                return self.unify_members(a, b, depth);
            }
            if self.plain_type(a) != self.plain_type(b) {
                self.fn_sites.var_sets.unsupported = true;
                return;
            }
            if let ([x], [y]) = (va.as_slice(), vb.as_slice()) {
                return self.fn_sites.var_sets.union(*x, *y);
            }
            self.fn_sites.var_sets.joins.push((a, b));
            return;
        }
        // Anonymous object types of two defs: their fields, at their type arguments.
        if let (Some((d, xs)), Some((e, ys))) = (self.anon_of(a), self.anon_of(b)) {
            if d != e {
                let fa = self.anon_field_tys(d);
                let fb = self.anon_field_tys(e);
                if fa.len() == fb.len() {
                    for (x, y) in fa.into_iter().zip(fb) {
                        let x = self.subst(x, &xs);
                        let y = self.subst(y, &ys);
                        self.unify_parts(x, y, depth + 1);
                    }
                }
                return;
            }
        }
        let ka = crate::types::children(self.ty.kind(a));
        let kb = crate::types::children(self.ty.kind(b));
        if ka.len() != kb.len() {
            return;
        }
        for (x, y) in ka.into_iter().zip(kb) {
            self.unify_parts(x, y, depth + 1);
        }
    }

    /// The variables among the members of error type `t`.
    pub(super) fn vars_of(&mut self, t: TyId) -> Vec<u32> {
        let ms = self.error_members(t);
        ms.into_iter().filter_map(|m| self.err_var(m)).collect()
    }

    /// Closure `d`, created for a site's type, throws `own`: add what its error type `decl`
    /// does not hold to the variables in `decl`. False when `decl` holds none.
    pub(crate) fn throw_into_vars(&mut self, decl: Option<TyId>, own: Option<TyId>) -> bool {
        let Some(decl) = decl else {
            return false;
        };
        let dv = self.vars_of(decl);
        let Some(&first) = dv.first() else {
            return false;
        };
        let allowed = self.error_members(decl);
        for m in own.map(|t| self.error_members(t)).unwrap_or_default() {
            if allowed.contains(&m) {
                continue;
            }
            let r = self.fn_sites.var_sets.find(first);
            match self.err_var(m) {
                Some(v) => {
                    let v = self.fn_sites.var_sets.find(v);
                    if v != r && !self.fn_sites.var_sets.edges[r as usize].contains(&v) {
                        self.fn_sites.var_sets.edges[r as usize].push(v);
                    }
                }
                None => {
                    // Only types another check can hold (`fn_types::seed_fn_sites`).
                    if self.port_thrown(m).is_none() {
                        return false;
                    }
                    if !self.fn_sites.var_sets.members[r as usize].contains(&m) {
                        self.fn_sites.var_sets.members[r as usize].push(m);
                    }
                }
            }
        }
        true
    }

    /// Assume every variable in `t`, at any depth, empty (a value converted as its type
    /// written without them).
    pub(crate) fn assume_empty_in(&mut self, t: TyId) {
        let mut seen = rustc_hash::FxHashSet::default();
        self.vars_deep(t, &mut seen);
    }

    fn vars_deep(&mut self, t: TyId, seen: &mut rustc_hash::FxHashSet<TyId>) {
        if !seen.insert(t) || !self.mentions_err_var(t) {
            return;
        }
        if let Some(v) = self.err_var(t) {
            self.fn_sites.var_sets.assumed.push((v, self.ty.never));
            return;
        }
        let mut parts = crate::types::children(self.ty.kind(t));
        if self.union_def(t).is_some() {
            parts.extend(self.union_members(t).unwrap_or_default());
        }
        // The fields of an anonymous object type, as `mentions_err_var` sees them.
        if let Some((d, _)) = self.anon_of(t) {
            parts.extend(self.anon_field_tys(d));
        }
        for p in parts {
            self.vars_deep(p, seen);
        }
    }

    /// Does `t` hold error-set variables, all of them std/proxy's traps' (at any depth)?
    pub(crate) fn only_trap_vars(&mut self, t: TyId) -> bool {
        if self.fn_sites.trap_vars.is_empty() {
            return false;
        }
        let mut seen = rustc_hash::FxHashSet::default();
        let mut stack = vec![t];
        while let Some(t) = stack.pop() {
            if !seen.insert(t) || !self.mentions_err_var(t) {
                continue;
            }
            if let Some(v) = self.err_var(t) {
                if !self.fn_sites.trap_vars.contains(&v) {
                    return false;
                }
                continue;
            }
            stack.extend(crate::types::children(self.ty.kind(t)));
            if self.union_def(t).is_some() {
                stack.extend(self.union_members(t).unwrap_or_default());
            }
            if let Some((d, _)) = self.anon_of(t) {
                stack.extend(self.anon_field_tys(d));
            }
        }
        true
    }

    /// `t` without the variables of std/proxy's traps, which a check assumes empty: a choice
    /// made by what a callback throws (`promiseThen` or `promiseThenThrows`) is the one a
    /// program whose traps throw nothing makes; when a trap does throw, the program is checked
    /// again with the solved sets.
    pub(crate) fn assume_trap_vars_empty(&mut self, t: Option<TyId>) -> Option<TyId> {
        let t = t?;
        if !self.mentions_err_var(t) {
            return Some(t);
        }
        let mut keep = vec![];
        for m in self.error_members(t) {
            match self.err_var(m) {
                Some(v) if self.fn_sites.trap_vars.contains(&v) => {
                    self.fn_sites.var_sets.assumed.push((v, self.ty.never))
                }
                _ => keep.push(m),
            }
        }
        self.error_union(&keep)
    }

    /// `t` without its variables, which a check assumes empty (a `catch` variable's type).
    pub(crate) fn assume_vars_empty(&mut self, t: Option<TyId>) -> Option<TyId> {
        let t = t?;
        if !self.mentions_err_var(t) {
            return Some(t);
        }
        let mut keep = vec![];
        for m in self.error_members(t) {
            match self.err_var(m) {
                Some(v) => self.fn_sites.var_sets.assumed.push((v, self.ty.never)),
                None => keep.push(m),
            }
        }
        self.error_union(&keep)
    }

    /// The error types each variable's set has, by the variable standing for those joined with it:
    /// what is stored into each, and into those that flow to it.
    fn err_var_sets(&mut self) -> (Vec<u32>, Vec<Vec<TyId>>) {
        let n = self.fn_sites.vars.len();
        self.fn_sites.var_sets.ensure(n.saturating_sub(1) as u32);
        let reps: Vec<u32> = (0..n as u32)
            .map(|v| self.fn_sites.var_sets.find(v))
            .collect();
        let mut sets: Vec<Vec<TyId>> = (0..n)
            .map(|v| self.fn_sites.var_sets.members[v].clone())
            .collect();
        loop {
            let mut changed = false;
            for r in 0..n {
                let edges = self.fn_sites.var_sets.edges[r].clone();
                for e in edges {
                    let e = reps[e as usize] as usize;
                    for m in sets[e].clone() {
                        if !sets[r].contains(&m) {
                            sets[r].push(m);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        (reps, sets)
    }

    /// Before the program is checked over a unit with packages in it: how much each variable's set
    /// has from them, which [`Self::solve_err_vars`] compares.
    pub(crate) fn note_package_vars(&mut self) {
        let (reps, sets) = self.err_var_sets();
        self.package_var_sets = reps.iter().map(|&r| sets[r as usize].len()).collect();
    }

    /// Solve the variables (a fixpoint over `i ⊇ j`), fill `FnSites::solved`, and check the
    /// function values stored as sites' types. False when the program must be checked again
    /// with the solved sets.
    pub(crate) fn solve_err_vars(&mut self) -> bool {
        let (reps, mut sets) = self.err_var_sets();
        // A package's function type the program stores more into than its unit knew.
        for (v, &known) in std::mem::take(&mut self.package_var_sets)
            .iter()
            .enumerate()
        {
            if sets[reps[v] as usize].len() > known {
                self.note_package_site(self.fn_sites.vars[v]);
            }
        }
        if let Some(common) = self.common_error().filter(|_| super::common::common().sets) {
            for s in sets.iter_mut().filter(|s| !s.is_empty()) {
                *s = vec![common];
            }
        }
        let mut ok = !self.fn_sites.var_sets.unsupported && self.fn_sites.reject_values == 0;
        self.fn_sites.sets_empty = Some(reps.iter().all(|&r| sets[r as usize].is_empty()));
        for (v, &r) in reps.iter().enumerate() {
            let s = self.error_union(&sets[r as usize]).unwrap_or(self.ty.never);
            let var = self.ty.intern(TyKind::Op(TyOp::ErrSite(v as u32), vec![]));
            self.fn_sites.solved.insert(var, s);
        }
        for (v, t) in std::mem::take(&mut self.fn_sites.var_sets.exact) {
            let want = self.solved_type(t);
            let have = self.error_union(&sets[reps[v as usize] as usize]);
            ok &= self.canon_error(Some(want)) == have;
        }
        // A check that reported errors, which the pairs taken as one type may have caused (a
        // type argument inferred from one), is checked again, as such a pair was before.
        let joins = std::mem::take(&mut self.fn_sites.var_sets.joins);
        ok &= joins.is_empty() || crate::analysis::error_count(self) == 0;
        for (a, b) in joins {
            let (a, b) = (self.solved_type(a), self.solved_type(b));
            ok &= self.canon_error(Some(a)) == self.canon_error(Some(b));
        }
        ok
    }

    /// Do the variables have the sets a check assumed (empty, or what was known then)?
    pub(crate) fn assumptions_hold(&mut self) -> bool {
        let assumed = std::mem::take(&mut self.fn_sites.var_sets.assumed);
        assumed.into_iter().all(|(v, t)| {
            let var = self.ty.intern(TyKind::Op(TyOp::ErrSite(v), vec![]));
            let s = self.fn_sites.solved.get(&var).copied();
            s.unwrap_or(self.ty.never) == t
        })
    }

    /// `t` with its variables replaced by their solved types.
    pub(crate) fn solved_type(&mut self, t: TyId) -> TyId {
        if let Some(&s) = self.fn_sites.solved.get(&t) {
            return s;
        }
        if !self.mentions_err_var(t) {
            return t;
        }
        let s = if let Some(r) = self.map_array_rest(t, &mut |cx, x| cx.solved_type(x)) {
            r
        } else if let Some(r) = self.map_kept_union(t, &mut |cx, x| cx.solved_type(x)) {
            r
        } else if let Some(orig) = self.union_members(t) {
            let ms: Vec<TyId> = orig.iter().map(|m| self.solved_type(*m)).collect();
            self.solved_union(&orig, &ms)
        } else {
            let k = self.ty.kind(t).clone();
            let k = crate::types::map_children(&k, &mut |x| self.solved_type(x));
            let out = self.ty.intern(k);
            self.ty.keep_readonly(t, out)
        };
        self.fn_sites.solved.insert(t, s);
        self.fn_sites.var_sets.note_first(s, t);
        s
    }

    /// The union of `ms`, the solved (or plain) forms of the members `orig` of a union with
    /// variables. A union's members are ordered by type id, and a solved member is interned
    /// later than the type it would be without variables: a new union def made here orders
    /// each member by the earlier of the two ids, the order it has without variables (and the
    /// order of its variants in VIR).
    pub(crate) fn solved_union(&mut self, orig: &[TyId], ms: &[TyId]) -> TyId {
        let before = self.unions.len();
        let u = self.error_union(ms).unwrap_or(self.ty.never);
        if self.unions.len() == before {
            return u;
        }
        let Some((d, args)) = self.union_def(u) else {
            return u;
        };
        let plain = |cx: &Self, t: TyId| {
            cx.union_def(t).is_none()
                && !matches!(
                    cx.ty.kind(t),
                    TyKind::Option(..) | TyKind::Never | TyKind::Unit
                )
        };
        if !args.is_empty() || !ms.iter().all(|m| plain(self, *m)) {
            return u;
        }
        let mut order: Vec<(u32, TyId)> = vec![];
        for (&o, &m) in orig.iter().zip(ms) {
            let vs = &self.fn_sites.var_sets;
            let key = vs.order_key(m).min(vs.order_key(o));
            match order.iter_mut().find(|(_, x)| *x == m) {
                Some(e) => e.0 = e.0.min(key),
                None => order.push((key, m)),
            }
        }
        // The order `union_with` gives a union (`Ctx::canon_key` of the type each member stands
        // for), so the solved union reads as the one written.
        let mut keyed: Vec<(std::rc::Rc<str>, u32, TyId)> = (order.into_iter())
            .map(|(k, m)| (self.canon_key(TyId(k)), m.0, m))
            .collect();
        keyed.sort();
        let order: Vec<TyId> = keyed.into_iter().map(|k| k.2).collect();
        self.reorder_union_def(d, &order);
        u
    }

    /// Every interned type that mentions a variable, with its solved form (for
    /// `crate::readonly::erase`).
    pub(crate) fn solved_types(&mut self) -> Vec<(TyId, TyId)> {
        if self.fn_sites.vars.is_empty() {
            return vec![];
        }
        let n = self.ty.table.len();
        let mut out = vec![];
        for i in 0..n {
            let t = TyId(i as u32);
            if self.mentions_err_var(t) {
                let s = self.solved_type(t);
                out.push((t, s));
            }
        }
        out
    }

    /// The solved sets as seeds for checking the program again (`FnSites::fallback`).
    pub(crate) fn var_seeds(&mut self) {
        self.fn_sites.fallback();
        // Every site of a variable: a function type's result `Promise<T>` shares its function
        // type's (`fn_types`), and a check without variables has a set for each.
        let mut spans: Vec<(TyId, velt_common::Span)> = (self.fn_sites.var_of.iter())
            .map(|(s, v)| (*v, *s))
            .collect();
        spans.sort_by_key(|(v, s)| (v.0, s.file, s.lo, s.hi));
        let seeds = self.seed_sets();
        for (var, span) in spans {
            let Some(ms) = seeds.get(&var).filter(|ms| !ms.is_empty()).cloned() else {
                continue;
            };
            let ps: Vec<_> = ms.into_iter().filter_map(|m| self.port_type(m)).collect();
            self.add_seed(span, ps);
        }
        self.bring_value_stores();
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    VarSets {
        parent, members, edges, closures, assumed, exact, joins, plain, first, plain_defs, mentions,
        unsupported,
    }
}
