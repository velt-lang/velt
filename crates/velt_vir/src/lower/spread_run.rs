//! The optional fields a spread literal copies from a source of its own type (`{ ...a, ...b }`),
//! by a function of the type (#6744). Sema writes them after the literal, a statement each:
//! `if (FieldPresent(b.f)) made.f = Share(b.f)` (velt_sema `spread_posts.rs`). In place that is a
//! test, a share, a drop and two stores for each field of each spread, in every function that
//! spreads the type; a type of 80 fields made one spread some 45 KB. A literal of
//! [`LEAST`] such statements or more calls `Glue::SpreadFields` once for each source instead, whose
//! code the type's spreads share. A shorter one stays in place.
//!
//! Where a later part of the literal runs code, a source is read into two variables for each field
//! first, and the posts read those: they become one object, `Glue::SpreadKeep`, which
//! `Glue::SpreadTake` moves to the new one.
//!
//! The run is reordered: from by field, then source, to by source, then field. That shows nowhere,
//! as every statement in it only reads variables and fields and stores to the new object, which
//! nothing else holds yet, and the parts of one field keep their order.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, Callee, ExprKind as K, Intrinsic as I, LocalId, StmtKind as S, TyId};

use super::glue::Glue;
use super::module_state::walk_block_all;
use super::operand::proj;
use super::{FnLower, LkMode, ScopeKind, Work};
use crate::vir::{self, Callee as To, Const, Operand, Place, Proj, Rvalue, Ty};

/// The fewest fields copied from one source that a call is made for.
const LEAST: usize = 40;

/// A call copies all fields of the type. Those the literal has from elsewhere are kept aside and put
/// back, which costs what the call saves on some: only where the type has [`WIDE`] fields, and at
/// most one in this many.
const OTHERS: usize = 16;
const WIDE: usize = 64;

/// How a function of the type copies its fields.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Another reference to each value, over the one that was there.
    Shares,
    /// The same, where there was none.
    Fills,
    /// The value moves, over the one that was there.
    Takes,
}

/// Where a field is copied from: an object variable, or the object that keeps what was read of one
/// ([`SpreadRuns::kept`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum From {
    Var(LocalId),
    Kept(LocalId),
}

/// A statement that sets `made.field` after its literal: from the same field of `from` where that is
/// present, or (`None`) in some other way.
struct Post {
    made: LocalId,
    field: u32,
    from: Option<From>,
}

/// What a block's posts may read besides the fields of an object variable.
#[derive(Default)]
struct Kept {
    /// The fields read into variables, by that of the presence flag: the value's, the source and
    /// the field.
    fields: FxHashMap<LocalId, (LocalId, LocalId, u32)>,
    /// The spreads' sources the block declares (spread_source.rs), whose objects are no proxies.
    sources: FxHashSet<LocalId>,
}

/// A run of posts: its length, each source's fields in the literal's order, and the statements that
/// stay.
struct Plan {
    len: usize,
    copies: Vec<(From, Vec<u32>)>,
    rest: Vec<usize>,
}

/// A source's fields read into variables ([`FnLower::read_run`]).
#[derive(Default)]
struct ReadRun {
    of: Option<(LocalId, TyId)>,
    /// Where in the run a field is read, the variable of its presence flag, the value's, the source and the field.
    pairs: Vec<(usize, LocalId, (LocalId, LocalId, u32))>,
    len: usize,
}

/// What a block's spreads have lowered ahead of their statements.
#[derive(Default)]
pub(super) struct SpreadRuns {
    /// The statements lowered already.
    done: FxHashSet<usize>,
    /// The statements before this one keep nothing.
    looked: usize,
    /// The posts before this one stay in place.
    stays: usize,
    kept: Kept,
    /// The object with the fields kept of each source, and whether it is still to drop.
    objects: Vec<(LocalId, vir::Local, vir::Local)>,
}

/// A field kept aside during a call (`keep_aside`).
type Aside = (Place, Place, TyId, vir::Local, vir::Local);

/// The variable and the field of `e`, a field of a variable.
fn field_of(e: &hir::Expr) -> Option<(LocalId, TyId, u32)> {
    let K::Field { base, index, .. } = &e.kind else {
        return None;
    };
    match base.kind {
        K::Local(l, _) => Some((l, base.ty, *index)),
        _ => None,
    }
}

/// `e`, one argument's intrinsic `of`.
fn arg_of(e: &hir::Expr, of: I) -> Option<&hir::Expr> {
    match &e.kind {
        K::Call {
            callee: Callee::Intrinsic(i),
            args,
        } if *i == of && args.len() == 1 => args.first(),
        _ => None,
    }
}

/// The variable `e` is.
fn local_of(e: &hir::Expr) -> Option<LocalId> {
    match e.kind {
        K::Local(l, _) => Some(l),
        _ => None,
    }
}

impl FnLower<'_, '_> {
    /// Is the statement `i` of the block `b` lowered already, or now with those after it (module
    /// docs)?
    pub(super) fn spread_run(&mut self, b: &hir::Block, i: usize, runs: &mut SpreadRuns) -> bool {
        if runs.done.contains(&i) {
            return true;
        }
        if self.dead() || self.mode != LkMode::Plain || i < runs.stays {
            return false;
        }
        if i >= runs.looked {
            self.keep_fields(b, i, runs);
            if runs.done.contains(&i) {
                return true;
            }
        }
        let Some(plan) = self.plan_run(&b.stmts[i..], &runs.kept) else {
            let posts = |s: &&hir::Stmt| self.post(s, &runs.kept).is_some();
            let run = b.stmts[i..].iter().take_while(posts).count();
            runs.stays = i + run;
            // Their variables have nothing: the fields are in the objects.
            if b.stmts[i..i + run].iter().any(|s| {
                matches!(
                    self.post(s, &runs.kept),
                    Some(Post {
                        from: Some(From::Kept(_)),
                        ..
                    })
                )
            }) {
                super::ice("a spread's fields are kept for a run that stays in place");
            }
            return false;
        };
        let Some(made) = self.post(&b.stmts[i], &runs.kept) else {
            return false;
        };
        for (from, fields) in plan.copies {
            let ty = self.info[made.made.0 as usize].ty;
            let (g, from, flag) = match from {
                From::Var(l) => (Glue::SpreadFields, self.local_place(l), None),
                From::Kept(l) => match runs.objects.iter().rev().find(|o| o.0 == l) {
                    Some(o) => (Glue::SpreadTake, Place::local(o.1), Some(o.2)),
                    None => super::ice("a spread's fields kept in no object"),
                },
            };
            let made = self.local_place(made.made);
            let to = self.content(&made, ty);
            let aside = self.keep_aside(&to, &fields, ty);
            let at = self.addr(to);
            self.copy_fields(g, at, from, &fields, ty);
            self.put_back(aside);
            if let Some(flag) = flag.filter(|_| self.take_frees(ty)) {
                self.set_made(flag, false);
            }
        }
        for at in plan.rest {
            self.stmt(&b.stmts[i + at]);
        }
        runs.done.extend(i..i + plan.len);
        true
    }

    /// The run of posts `stmts` begins with, where it is worth calls.
    fn plan_run(&mut self, stmts: &[hir::Stmt], kept: &Kept) -> Option<Plan> {
        let first = self.post(stmts.first()?, kept)?;
        let mut run = vec![];
        for s in stmts {
            match self.post(s, kept) {
                Some(p) if p.made == first.made => run.push(p),
                _ => break,
            }
        }
        // A field one post of sets in another way stays in place.
        let stays: FxHashSet<u32> = (run.iter().filter(|p| p.from.is_none()))
            .map(|p| p.field)
            .collect();
        // Each source's fields, and which of two sources' parts of a field comes first.
        let mut sources: Vec<(From, Vec<u32>)> = vec![];
        let mut parts: FxHashMap<u32, Vec<From>> = FxHashMap::default();
        let mut before: FxHashSet<(From, From)> = FxHashSet::default();
        let mut rest = vec![];
        for (at, p) in run.iter().enumerate() {
            let from = match p.from {
                Some(from) if !stays.contains(&p.field) => from,
                _ => {
                    rest.push(at);
                    continue;
                }
            };
            match sources.iter_mut().find(|s| s.0 == from) {
                Some(s) => s.1.push(p.field),
                None => sources.push((from, vec![p.field])),
            }
            let earlier = parts.entry(p.field).or_default();
            before.extend(earlier.iter().map(|&e| (e, from)));
            earlier.push(from);
        }
        // `{ ...a, ...b, ...a }` has no order by source.
        if before.iter().any(|(a, b)| a == b) {
            return None;
        }
        let ty = self.info[first.made.0 as usize].ty;
        let all = self.copied_count(ty);
        let few = |others: usize| others == 0 || all >= WIDE && others * OTHERS <= all;
        let worth = |n: usize| n >= LEAST && few(all - n);
        if sources.is_empty() || !sources.iter().all(|s| worth(s.1.len())) {
            return None;
        }
        // In the literal's order: a source after all that come before it.
        let mut copies: Vec<(From, Vec<u32>)> = vec![];
        while !sources.is_empty() {
            let left: Vec<From> = sources.iter().map(|s| s.0).collect();
            let free = |f: From| !left.iter().any(|&b| before.contains(&(b, f)));
            let at = left.iter().position(|&f| free(f))?;
            copies.push(sources.remove(at));
        }
        Some(Plan {
            len: run.len(),
            copies,
            rest,
        })
    }

    /// The post the statement `s` is: one that only reads variables and fields.
    fn post(&mut self, s: &hir::Stmt, kept: &Kept) -> Option<Post> {
        let (cond, s) = match &s.kind {
            S::If {
                cond,
                then,
                els: None,
            } if then.value.is_none() && then.stmts.len() == 1 => (Some(&**cond), &then.stmts[0]),
            _ => (None, s),
        };
        let S::Expr(e) = &s.kind else {
            return None;
        };
        let K::Assign { place, value } = &e.kind else {
            return None;
        };
        let (made, made_ty, field) = field_of(place)?;
        let K::Field { base, .. } = &place.kind else {
            return None;
        };
        if !self.spread_result(base) || !self.plain_read(value, kept) {
            return None;
        }
        let asked = match cond {
            Some(c) => match arg_of(c, I::FieldPresent) {
                Some(f) if self.plain_read(f, kept) => Some(f),
                None if local_of(c).is_some() => Some(c),
                _ => return None,
            },
            None => None,
        };
        let ty = self.sub(made_ty);
        let value = arg_of(value, I::Share).unwrap_or(value);
        let from = match asked.map(|a| (field_of(a), local_of(a))) {
            Some((Some(asked), _)) if field_of(value) == Some(asked) => {
                let same = asked.2 == field && self.sub(asked.1) == ty;
                let of = same && self.is_of(asked.0, ty, kept);
                of.then_some(From::Var(asked.0))
            }
            Some((_, Some(flag))) => match (kept.fields.get(&flag), local_of(value)) {
                // (Of this type: one of a narrower type has the field in the same place.)
                (Some(&(v, from, f)), Some(l)) if v == l && f == field => {
                    (self.info[from.0 as usize].ty == ty).then_some(From::Kept(from))
                }
                _ => None,
            },
            _ => None,
        };
        let own = self.plain_var(made, ty) && self.copies_field(ty, field);
        Some(Post {
            made,
            field,
            from: from.filter(|_| own),
        })
    }

    /// Is `e` the read of a variable, or of a field of one no trap answers?
    fn plain_read(&mut self, e: &hir::Expr, kept: &Kept) -> bool {
        let e = match &e.kind {
            K::WrapSome(x) => x,
            _ => e,
        };
        let e = arg_of(e, I::Share).unwrap_or(e);
        match field_of(e) {
            Some((l, ty, _)) => {
                let ty = self.sub(ty);
                !self.cx.proxiable(ty) || self.is_source_var(l) || kept.sources.contains(&l)
            }
            None => local_of(e).is_some(),
        }
    }

    /// Is the variable `l` an object of type `ty` in a place of its own?
    fn plain_var(&self, l: LocalId, ty: TyId) -> bool {
        let i = &self.info[l.0 as usize];
        i.vir.is_some() && !i.cell && i.ty == ty
    }

    /// [`Self::plain_var`], or one that will be: a spread's source the block declares further on.
    fn is_of(&self, l: LocalId, ty: TyId, kept: &Kept) -> bool {
        let i = &self.info[l.0 as usize];
        (i.vir.is_some() || kept.sources.contains(&l)) && !i.cell && i.ty == ty
    }

    /// The fields of one source that the statements `stmts` begin with read into variables, each with where its two
    /// are: the source, its type, the fields, and how many statements that is.
    fn read_run(&mut self, stmts: &[hir::Stmt], kept: &Kept) -> ReadRun {
        let mut run = ReadRun::default();
        let mut flag: Option<(LocalId, u32)> = None;
        for s in stmts {
            let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            else {
                break;
            };
            let asked = arg_of(init, I::FieldPresent);
            let read = asked.or(arg_of(init, I::Share)).unwrap_or(init);
            let Some((l, ty, f)) = field_of(read) else {
                break;
            };
            if run.of.is_some_and(|o| o != (l, ty)) || !self.plain_read(read, kept) {
                break;
            }
            run.of = Some((l, ty));
            match (asked, flag.take()) {
                (Some(_), _) => flag = Some((*local, f)),
                (None, Some((p, of))) if of == f => {
                    run.pairs.push((run.len - 1, p, (*local, l, f)))
                }
                _ => {}
            }
            run.len += 1;
        }
        run
    }

    /// Where the statements of `b` from `i` read a spread's source into variables, as a later part of
    /// the literal runs code (velt_sema `written_order.rs`): `const p = FieldPresent(a.f), v =
    /// Share(a.f)` for each field. The variables only a run of posts reads become one object, copied
    /// and dropped as one.
    fn keep_fields(&mut self, b: &hir::Block, i: usize, runs: &mut SpreadRuns) {
        let ReadRun { of, mut pairs, len } = self.read_run(&b.stmts[i..], &runs.kept);
        let end = i + len;
        pairs.iter_mut().for_each(|p| p.0 += i);
        runs.looked = end.max(i + 1);
        let Some((from, ty)) = of.filter(|_| pairs.len() >= LEAST) else {
            return;
        };
        let ty = self.sub(ty);
        // A temporary doesn't outlive a suspension.
        if self.asyncx.is_some() || self.in_generator() || !self.plain_var(from, ty) {
            return;
        }
        let mut uses: FxHashMap<LocalId, usize> = FxHashMap::default();
        let mut count = |e: &hir::Expr| {
            if let K::Local(l, _) = e.kind {
                *uses.entry(l).or_default() += 1;
            }
        };
        walk_block_all(b, &mut count);
        let once = |l: LocalId| uses.get(&l) == Some(&1);
        pairs.retain(|(_, p, (v, _, f))| once(*p) && once(*v) && self.copies_field(ty, *f));
        let mut kept = Kept {
            fields: runs.kept.fields.clone(),
            ..Kept::default()
        };
        kept.fields.extend(pairs.iter().map(|p| (p.1, p.2)));
        for s in &b.stmts[end..] {
            if let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            {
                if self.spread_source(init).is_some() {
                    kept.sources.insert(*local);
                }
            }
        }
        // The posts of several sources are one run: those of the ones read after this are kept too, when it is
        // their turn, by this very plan.
        let mut at = end;
        while at < b.stmts.len() {
            let more = self.read_run(&b.stmts[at..], &kept);
            at += more.len.max(1);
            let Some((of, of_ty)) = more.of.filter(|_| more.pairs.len() >= LEAST) else {
                continue;
            };
            if self.is_of(of, ty, &kept) && self.sub(of_ty) == ty {
                let fields = more.pairs.iter().filter(|p| once(p.1) && once(p.2 .0));
                kept.fields.extend(fields.map(|p| (p.1, p.2)));
            }
        }
        // (From where a run begins alone: one that is not worth it stays as a whole, `SpreadRuns::stays`.)
        let (mut plan, mut at) = (None, end);
        while plan.is_none() && at < b.stmts.len() {
            plan = self.plan_run(&b.stmts[at..], &kept);
            let posts = |s: &&hir::Stmt| self.post(s, &kept).is_some();
            at += b.stmts[at..].iter().take_while(posts).count().max(1);
        }
        let copied = |f: u32| {
            let of = plan.iter().flat_map(|p| &p.copies);
            of.into_iter()
                .any(|c| c.0 == From::Kept(from) && c.1.contains(&f))
        };
        pairs.retain(|p| copied(p.2 .2));
        if pairs.is_empty() {
            return;
        }
        let vt = self.cx.ty(ty);
        let object = self.temp(vt);
        let to = self.addr(Place::local(object));
        let fields: Vec<u32> = pairs.iter().map(|p| p.2 .2).collect();
        let at = self.local_place(from);
        self.copy_fields(Glue::SpreadKeep, to, at, &fields, ty);
        let flag = self.temp(Ty::Bool);
        self.set_made(flag, true);
        self.own_flagged(Place::local(object), ty, flag);
        runs.objects.push((from, object, flag));
        for (at, p, kept) in pairs {
            runs.done.extend([at, at + 1]);
            runs.kept.fields.insert(p, kept);
        }
    }

    /// Does `Glue::SpreadTake` leave nothing to drop? It moves all an object that keeps fields has,
    /// and frees its block, which only it holds: not one weak references may be to (rc.rs).
    fn take_frees(&mut self, ty: TyId) -> bool {
        !self.cx.weak_capable(ty)
    }

    /// Does `Glue::SpreadFields` of `ty` copy field `i`? Not one an object holds out of line or
    /// weakly, nor an `any`, whose empty slot may hold `undefined`.
    pub(super) fn copies_field(&mut self, ty: TyId, i: u32) -> bool {
        let Some((d, _)) = self.plain_adt(ty) else {
            return false;
        };
        let f = &self.cx.adt_def(d).fields[i as usize];
        if !f.presence || f.cell || f.weak || self.cx.is_class(ty) {
            return false;
        }
        let fty = self.cx.member_ty(ty, i);
        !self.cx.is_unit(fty) && !self.cx.is_dynamic(fty)
    }

    /// How many fields does `Glue::SpreadFields` of `ty` copy?
    fn copied_count(&mut self, ty: TyId) -> usize {
        let n = self.cx.adt_field_tys(ty).len() as u32;
        (0..n).filter(|&i| self.copies_field(ty, i)).count()
    }

    /// The fields of the new object at `made` that a call copies besides `fields`: each one's place,
    /// that of its flag, and what both hold, taken out.
    fn keep_aside(&mut self, made: &Place, fields: &[u32], ty: TyId) -> Vec<Aside> {
        let mut aside = vec![];
        for i in 0..self.cx.adt_field_tys(ty).len() as u32 {
            if fields.contains(&i) || !self.copies_field(ty, i) {
                continue;
            }
            let Some(flag) = self.cx.presence_slot(ty, i) else {
                continue;
            };
            let fty = self.cx.member_ty(ty, i);
            let at = proj(made, Proj::Field(self.cx.vir_field(ty, i)));
            let flag = proj(made, Proj::Field(flag));
            let vt = self.cx.ty(fty);
            let value = self.copy_to_temp(Operand::Copy(at.clone()), vt);
            let set = self.copy_to_temp(Operand::Copy(flag.clone()), Ty::Bool);
            if self.cx.needs_drop(fty) {
                let none = self.none_value(fty);
                self.assign(at.clone(), Rvalue::Use(none));
            }
            aside.push((at, flag, fty, value, set));
        }
        aside
    }

    /// After the call: the fields kept `aside` hold what they held.
    fn put_back(&mut self, aside: Vec<Aside>) {
        for (at, flag, fty, value, set) in aside {
            self.drop_glue(at.clone(), fty);
            self.store(at, Operand::Copy(Place::local(value)));
            self.assign(flag, Rvalue::Use(Operand::Copy(Place::local(set))));
        }
    }

    /// A call of `g`, `Glue::SpreadFields`, `Glue::SpreadKeep` or `Glue::SpreadTake`: the fields the
    /// object at `from` has, `fields` of which are wanted, to `to`.
    fn copy_fields(&mut self, g: Glue, to: Operand, from: Place, fields: &[u32], ty: TyId) {
        for &f in fields {
            self.cx.note_proxy_read(ty, f);
        }
        self.note_fields_written(ty);
        let from = self.content(&from, ty);
        let from = self.addr(from);
        let f = self.cx.func(Work::Glue(g, ty));
        self.call(To::Func(f), vec![to, from], None, false);
    }

    /// `Glue::SpreadFields` of the object type `ty`: `(made, from)`, each present optional field of
    /// the object at `from` another reference in the one at `made`;
    /// `Glue::SpreadTake`: `(made, from)`, moved out of `from` (`takes`), a [`Glue::SpreadKeep`]'s.
    pub(super) fn spread_fields_glue(
        &mut self,
        (made, from): (vir::Local, vir::Local),
        takes: bool,
        ty: TyId,
    ) {
        self.push_scope(ScopeKind::Block);
        let payload = self.cx.payload_ty(ty);
        let block = Operand::Copy(Place::local(from));
        let [made, from] = [made, from].map(|p| proj(&Place::local(p), Proj::Deref(payload)));
        let way = if takes { Way::Takes } else { Way::Shares };
        self.copy_present([&made, &from], way, ty);
        if takes && self.cx.boxed(ty) && self.take_frees(ty) {
            self.boxed_free(block, ty);
        }
        self.pop_scope();
        self.terminate(vir::Terminator::Return(super::unit()));
    }

    /// `Glue::SpreadKeep` of the object type `ty`: `(out, from)`, a new object at `out` with the
    /// fields `Glue::SpreadFields` copies, and no value in the others.
    pub(super) fn spread_keep_glue(&mut self, (out, from): (vir::Local, vir::Local), ty: TyId) {
        self.push_scope(ScopeKind::Block);
        let (mut ops, mut flags) = (vec![], vec![]);
        for (i, fty) in self.cx.adt_field_tys(ty).into_iter().enumerate() {
            if self.cx.presence_slot(ty, i as u32).is_some() {
                flags.push(Operand::Const(Const::Bool(false), Ty::Bool));
            }
            if self.cx.is_unit(fty) {
                ops.push(super::unit());
                continue;
            }
            let vt = self.cx.ty(fty);
            let val = Place::local(self.temp(vt));
            match self.copies_field(ty, i as u32) {
                true => {
                    let none = self.none_value(fty);
                    self.assign(val.clone(), Rvalue::Use(none));
                }
                false => self.zero_slot(&val, vt),
            }
            ops.push(Operand::Copy(val));
        }
        ops.extend(flags);
        let new = self.build_agg(ty, ops);
        let new = self.place_of(new, ty);
        let payload = self.cx.payload_ty(ty);
        let from = proj(&Place::local(from), Proj::Deref(payload));
        let to = self.content(&new, ty);
        self.copy_present([&to, &from], Way::Fills, ty);
        let vt = self.cx.ty(ty);
        self.assign(
            proj(&Place::local(out), Proj::Deref(vt)),
            Rvalue::Use(Operand::Copy(new)),
        );
        // The caller's now.
        self.scopes.pop();
        self.terminate(vir::Terminator::Return(super::unit()));
    }

    /// The code of [`Self::spread_fields_glue`], between two objects.
    fn copy_present(&mut self, [made, from]: [&Place; 2], way: Way, ty: TyId) {
        for i in 0..self.cx.adt_field_tys(ty).len() as u32 {
            if !self.copies_field(ty, i) {
                continue;
            }
            let (Some(flag), fty) = (self.cx.presence_slot(ty, i), self.cx.member_ty(ty, i)) else {
                continue;
            };
            let slot = self.cx.vir_field(ty, i);
            let (has, next) = (self.new_block(), self.new_block());
            let there = Operand::Copy(proj(from, Proj::Field(flag)));
            self.branch(there, has, next);
            self.switch_to(has);
            let old = proj(from, Proj::Field(slot));
            let at = proj(made, Proj::Field(slot));
            let v = match way == Way::Takes {
                true => Operand::Copy(old.clone()),
                false => self.share_value(Operand::Copy(old.clone()), fty),
            };
            if way != Way::Fills && self.cx.needs_drop(fty) {
                let vt = self.cx.ty(fty);
                let v = self.copy_to_temp(v, vt);
                self.drop_glue(at.clone(), fty);
                self.store(at, Operand::Copy(Place::local(v)));
            } else {
                self.store(at, v);
            }
            let yes = Operand::Const(Const::Bool(true), Ty::Bool);
            self.assign(proj(made, Proj::Field(flag)), Rvalue::Use(yes));
            if way == Way::Takes && !self.take_frees(ty) && self.cx.needs_drop(fty) {
                let none = self.none_value(fty);
                self.assign(old, Rvalue::Use(none));
            }
            self.goto(next);
            self.switch_to(next);
        }
    }
}
