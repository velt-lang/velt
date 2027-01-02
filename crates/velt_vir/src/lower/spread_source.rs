//! The source of a spread that may be a typed proxy or a view (velt_sema `spread_sources`, #4711):
//! `const <source> = <proxy> ? <fields> as T : x`. The variable holds the pointer `x` holds, not
//! counted, or where `x` is a proxy a new object of its entries, dropped with the variable's scope
//! under a flag (where a later part of the literal runs code, either is counted and dropped so). So a
//! spread of a plain object is one test of a bit and the reads of the fields
//! themselves, and what a proxy needs is one branch: the calls that read its entries, then
//! `Glue::SpreadCopy`, one function per type, which makes the object. Nothing the hot path keeps in
//! a register has its address taken there.
//!
//! The object holds what the literal reads, no more: a field it doesn't read (a later part gives
//! it) is not converted, so its value needn't be of the field's type, and is left empty (zero,
//! nothing to drop), and so is a required one the proxy lacks that the literal asks for
//! (`FieldPresent`) before it reads it. A required one it only reads is the `TypeError` of
//! converting `undefined`.

use velt_sema::hir::{self, LocalId, TyId, TyKind};
use velt_sema::spread_sources::{self, Reads};

use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, ice, unit, FnLower, ScopeKind, Work};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// What the literal does with a field, a byte of the glue's second argument.
const UNREAD: u8 = b'0';
const READ: u8 = b'1';
const ASKED: u8 = b'2';

/// What an object lacks is a bit for each of its fields, in words of this many.
const WORD: u32 = 64;

/// How many keys a key order word has room for.
const KEYS: u32 = velt_sema::key_order::MAX_PER_OBJECT_KEYS as u32;

/// A spread's source variable in scope.
pub(super) struct SourceVar {
    local: LocalId,
    vir: Option<vir::Local>,
    /// Whether the object is one made of a proxy's fields.
    made: Option<vir::Local>,
    /// The order the proxy gave them in, a key order word of their indices.
    order: Option<vir::Local>,
    /// The required fields it lacks: each word a field asked for is in.
    lacks: Vec<(u32, vir::Local)>,
}

impl FnLower<'_, '_> {
    /// The source `init` declares ([`spread_sources::source`]).
    pub(super) fn spread_source<'e>(
        &mut self,
        init: &'e hir::Expr,
    ) -> Option<spread_sources::Source<'e>> {
        let s = spread_sources::source(init)?;
        let t = self.sub(s.fields.ty);
        matches!(self.cx.kind(t), TyKind::Array(_)).then_some(s)
    }

    /// Before the statement `s`, with `rest` left of its block: how a spread source it declares is
    /// read.
    pub(super) fn note_spread_reads(
        &mut self,
        s: &hir::Stmt,
        rest: (&[hir::Stmt], Option<&hir::Expr>),
    ) {
        if let hir::StmtKind::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if self.spread_source(init).is_some() {
                self.spread_reads = Some(spread_sources::reads(*local, rest.0, rest.1));
            }
        }
    }

    /// `let local = init` of a spread's source (module docs). `false`: `init` is none.
    pub(super) fn let_spread_source(&mut self, local: LocalId, init: &hir::Expr) -> bool {
        let Some(s) = self.spread_source(init) else {
            return false;
        };
        let Some(reads) = self.spread_reads.take() else {
            ice("a spread source's `let` whose block was not looked at");
        };
        let t = self.sub(s.ty);
        let plain = self.place_expr(s.plain);
        if self.dead() {
            return true;
        }
        let whole = self.sub(init.ty);
        let out = self.local_place(local);
        let var = self.info[local.0 as usize].vir;
        let (mut lacks, mut is_made, mut order) = (vec![], None, None);
        if matches!(self.cx.kind(t), TyKind::Adt(d, _) if matches!(self.cx.hir.def(d), hir::Def::Adt(_)))
        {
            for i in 0..self.cx.adt_field_tys(t).len() as u32 {
                self.cx.note_proxy_read(t, i);
            }
        }
        if self.cx.proxiable(t) && self.cx.ty(t) == Ty::Ptr {
            let asked = reads.asked.iter();
            let mut words: Vec<u32> = (asked.filter(|i| self.lack_said(t, **i)))
                .map(|i| i / WORD)
                .collect();
            words.sort_unstable();
            words.dedup();
            lacks = (words.into_iter())
                .map(|w| (w, self.temp(Ty::U64)))
                .collect();
            let (made, flag) = (self.temp(Ty::Ptr), self.temp(Ty::Bool));
            let word = self.temp(Ty::U64);
            (is_made, order) = (Some(flag), Some(word));
            let cond = self.expr(s.proxy);
            let (cold, hot, join) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(cond, cold, hot);
            self.switch_to(cold);
            self.push_scope(ScopeKind::Temps);
            let kept = self.source_kept(&plain, whole, t);
            self.spread_copy((s.fields, &reads), t, made, (word, &lacks), kept);
            if !self.dead() {
                self.set_made(flag, true);
                let v = Operand::Copy(Place::local(made));
                let v = match self.cx.ty(whole) {
                    Ty::Agg(a) => Rvalue::Aggregate(a, vec![FnLower::ctrue(), v]),
                    _ => Rvalue::Use(v),
                };
                self.assign(out.clone(), v);
            }
            self.pop_scope();
            if !self.dead() {
                self.goto(join);
            }
            self.switch_to(hot);
            self.set_made(flag, false);
            for l in std::iter::once(word).chain(lacks.iter().map(|l| l.1)) {
                self.assign(Place::local(l), Rvalue::Use(cint(0, Ty::U64)));
            }
            let v = self.source_value(plain, whole, s.held);
            self.assign(out.clone(), Rvalue::Use(v));
            self.goto(join);
            self.switch_to(join);
            if !s.held {
                self.own_flagged(Place::local(made), t, flag);
            }
        } else {
            let v = self.source_value(plain, whole, s.held);
            self.assign(out.clone(), Rvalue::Use(v));
        }
        if s.held {
            // Not as a temporary, which a read of the variable would take over (`take_temp`).
            let flag = self.temp(Ty::Bool);
            self.set_made(flag, true);
            self.own_flagged(out, whole, flag);
        }
        self.spread_vars.push(SourceVar {
            local,
            vir: var,
            made: is_made,
            order,
            lacks,
        });
        true
    }

    /// The plain source at `place`, of type `t`: another reference to it where the variable is
    /// `held`.
    fn source_value(&mut self, place: Place, t: TyId, held: bool) -> Operand {
        match held {
            true => self.share_value(Operand::Copy(place), t),
            false => Operand::Copy(place),
        }
    }

    /// Does `SourceVar::lacks` say whether field `index` of a `t` is there?
    fn lack_said(&mut self, t: TyId, index: u32) -> bool {
        self.cx.presence_slot(t, index).is_none()
    }

    /// The type `Glue::SpreadCopy` writes the bits of what an object of type `t` lacks in, and
    /// its number of words.
    fn lacks_ty(&mut self, t: TyId) -> (Ty, u32) {
        match (self.cx.adt_field_tys(t).len() as u32).div_ceil(WORD) {
            0 | 1 => (Ty::U64, 1),
            n => {
                let words = vec![Ty::U64; n as usize];
                (Ty::Agg(self.cx.new_agg("spread lacks".into(), &words)), n)
            }
        }
    }

    /// Word `w` of `bits`, of [`Self::lacks_ty`]'s type.
    fn lacks_word(bits: &Place, ty: Ty, w: u32) -> Place {
        match ty {
            Ty::Agg(_) => proj(bits, Proj::Field(w)),
            _ => bits.clone(),
        }
    }

    pub(super) fn set_made(&mut self, flag: vir::Local, to: bool) {
        let v = Operand::Const(vir::Const::Bool(to), Ty::Bool);
        self.assign(Place::local(flag), Rvalue::Use(v));
    }

    /// Whether the proxy at `plain` (of type `whole`: a `t`, or one or-nothing) is a view that
    /// keeps its numbers (any_kept.rs).
    fn source_kept(&mut self, plain: &Place, whole: TyId, t: TyId) -> Operand {
        if !self.builds_integers(t) {
            return Operand::Const(vir::Const::Bool(false), Ty::Bool);
        }
        let p = match self.cx.ty(whole) {
            Ty::Agg(_) => proj(plain, Proj::Field(1)),
            _ => plain.clone(),
        };
        let u = self.proxy_untag(Operand::Copy(p));
        self.object_view_kept(&u)
    }

    /// The object of type `t` with the `fields` of a proxy, into `made`; `kept`: its numbers are
    /// kept, or stop.
    fn spread_copy(
        &mut self,
        (fields, reads): (&hir::Expr, &Reads),
        t: TyId,
        made: vir::Local,
        (order, lacks): (vir::Local, &[(u32, vir::Local)]),
        kept: Operand,
    ) {
        let list_ty = self.sub(fields.ty);
        let outer = std::mem::replace(&mut self.known_proxy, true);
        let list = self.expr(fields);
        self.known_proxy = outer;
        if self.dead() {
            return;
        }
        let list = self.place_of(list, list_ty);
        let list = self.addr(list);
        let uses: String = (0..self.cx.adt_field_tys(t).len() as u32)
            .map(|i| {
                let asked = reads.asked.contains(&i) && self.lack_said(t, i);
                char::from(match reads.read.contains(&i) {
                    false => UNREAD,
                    true if asked => ASKED,
                    true => READ,
                })
            })
            .collect();
        let uses = self.str_lit(&uses);
        let uses = Place::local(self.copy_to_temp(uses, Ty::Agg(vir::STR_AGG)));
        let uses = self.str_data(&uses);
        // Where the glue writes: apart from `order` and `lacks`, which the hot path sets.
        let (bits_ty, _) = self.lacks_ty(t);
        let (word, bits) = (self.temp(Ty::U64), self.temp(bits_ty));
        let to = [word, bits].map(|l| self.addr(Place::local(l)));
        let f = self.cx.func(Work::Glue(Glue::SpreadCopy, t));
        // What a field of another type is refused with, where the one error type of all takes it.
        let one = self.cx.hir.types().one_error;
        let err = one.map(|e| {
            let evt = self.cx.ty(e);
            (Place::local(self.temp(evt)), e)
        });
        let ea = match &err {
            Some((err, _)) => self.addr(err.clone()),
            None => cint(0, Ty::Ptr),
        };
        let args = [list, uses].into_iter().chain(to).chain([kept, ea]);
        self.call(
            Callee::Func(f),
            args.collect(),
            Some(Place::local(made)),
            false,
        );
        if let Some((err, e)) = err {
            let none = Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(made)),
                cint(0, Ty::Ptr),
            );
            let none = self.rvalue_temp(Ty::Bool, none);
            let (refused, good) = (self.new_block(), self.new_block());
            self.branch(none, refused, good);
            self.switch_to(refused);
            self.fill_throw_loc();
            self.trap_error_reported(|lw| lw.route_error(Operand::Copy(err), e));
            self.switch_to(good);
        }
        let word = Operand::Copy(Place::local(word));
        self.assign(Place::local(order), Rvalue::Use(word));
        for &(w, l) in lacks {
            let bits = Self::lacks_word(&Place::local(bits), bits_ty, w);
            self.assign(Place::local(l), Rvalue::Use(Operand::Copy(bits)));
        }
    }

    /// Whether the source variable `local` holds an object made of a proxy's fields, and the order
    /// of its keys: `None` when it is none or can't hold one.
    pub(super) fn made_source(&self, local: LocalId) -> Option<(Place, Place)> {
        let v = self.spread_vars.iter().rev().find(|v| v.local == local)?;
        Some((Place::local(v.made?), Place::local(v.order?)))
    }

    /// Whether `base`, a spread's source in scope, is an object made of a proxy's fields; `None` when
    /// it is no such source or can't be one.
    pub(super) fn is_made(&self, base: &hir::Expr) -> Option<Operand> {
        let at = |v: &&SourceVar| spread_sources::is_source(base, v.local);
        let made = self.spread_vars.iter().rev().find(at)?.made?;
        Some(Operand::Copy(Place::local(made)))
    }

    /// Is `local` a spread's source in scope?
    pub(super) fn is_source_var(&self, local: LocalId) -> bool {
        self.spread_vars.iter().any(|v| v.local == local)
    }

    /// Is `base` a spread's source in scope, whose object is no proxy?
    pub(super) fn is_spread_source(&self, base: &hir::Expr) -> bool {
        (self.spread_vars.iter()).any(|v| spread_sources::is_source(base, v.local))
    }

    /// Is `p` the pointer a spread's source in scope holds?
    pub(super) fn is_spread_place(&self, p: &Place) -> bool {
        let deref = |x: &Proj| matches!(x, Proj::Deref(_));
        self.spread_vars.iter().any(|v| v.vir == Some(p.local)) && !p.proj.iter().any(deref)
    }

    /// `FieldPresent` of the required field `index` of a spread's source `base`.
    pub(super) fn source_gives(&mut self, base: &hir::Expr, index: u32) -> Option<Operand> {
        let at = |v: &&SourceVar| spread_sources::is_source(base, v.local);
        let words = &self.spread_vars.iter().rev().find(at)?.lacks;
        let word = words.iter().find(|l| l.0 == index / WORD).map(|l| l.1);
        let t = self.sub(base.ty);
        if self.cx.presence_slot(t, index).is_some() {
            return None;
        }
        let Some(word) = word else {
            return Some(FnLower::ctrue());
        };
        let bit = cint(1 << (index % WORD), Ty::U64);
        let and = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(Place::local(word)), bit);
        let bit = self.rvalue_temp(Ty::U64, and);
        let zero = cint(0, Ty::U64);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, bit, zero)))
    }

    /// `Glue::SpreadCopy` of the object type `ty`: `(fields: *any[], uses: *u8, order: *u64,
    /// lacks: *u64, kept: bool, err: *E) -> object` (`lacks`: a word per 64 fields; `kept`: any_kept.rs),
    /// the object of a proxy's `fields`,
    /// two elements each: its place
    /// among the proxy's keys, `undefined` where the proxy lacks it, and the value. With one error type
    /// for all, null and the `TypeError` at `err` where a value isn't of its field's type.
    pub(super) fn spread_copy_glue(&mut self, args: [vir::Local; 6], ty: TyId) {
        let [fields, uses, order, lacks, kept, err] = args;
        let Some(e) = self.cx.hir.types().one_error else {
            self.spread_copy_body([fields, uses, order, lacks, kept], ty);
            return;
        };
        let evt = self.cx.ty(e);
        let caught = self.new_local(evt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: e,
        });
        self.cast_routes = true;
        // (A view among them converts its values where they are read.)
        self.cast_fail.written = true;
        let vals = self.spread_copy_body([fields, uses, order, lacks, kept], ty);
        self.scopes.pop();
        self.switch_to(handler);
        // Those converted; the others are empty.
        for (val, fty) in vals {
            self.drop_glue(val, fty);
        }
        let to = proj(&Place::local(err), Proj::Deref(evt));
        self.assign(to, Rvalue::Use(Operand::Copy(Place::local(caught))));
        self.terminate(Terminator::Return(cint(0, Ty::Ptr)));
    }

    /// The body of [`Self::spread_copy_glue`]. What it returns are the values of the fields, each empty
    /// until it is converted: whoever takes the error of one drops them all, written once and not at each
    /// field for those before it.
    fn spread_copy_body(
        &mut self,
        [fields, uses, order, lacks, kept]: [vir::Local; 5],
        ty: TyId,
    ) -> Vec<(Place, TyId)> {
        self.push_scope(ScopeKind::Block);
        let kept = Operand::Copy(Place::local(kept));
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let anys = self.cx.intern(TyKind::Array(any));
        let list = self.deref_param(fields, anys);
        let list = self.content(&list, anys);
        let word = self.temp(Ty::U64);
        let (bits_ty, words) = self.lacks_ty(ty);
        let bits: Vec<vir::Local> = (0..words).map(|_| self.temp(Ty::U64)).collect();
        for l in std::iter::once(word).chain(bits.iter().copied()) {
            self.assign(Place::local(l), Rvalue::Use(cint(0, Ty::U64)));
        }
        let (mut ops, mut flags) = (vec![], vec![]);
        let tys = self.cx.adt_field_tys(ty);
        let mut vals = vec![];
        for &fty in &tys {
            if self.cx.is_unit(fty) {
                continue;
            }
            let vt = self.cx.ty(fty);
            let val = Place::local(self.temp(vt));
            self.zero_slot(&val, vt);
            vals.push((val, fty));
        }
        let mut next_val = vals.iter().map(|v| v.0.clone());
        for (i, fty) in tys.into_iter().enumerate() {
            let i = i as u32;
            let at = |k: u32| cint(i128::from(2 * i + k), Ty::U64);
            let key = self.elem_place(&list, at(0), any);
            let value = self.elem_place(&list, at(1), any);
            let tag = self.any_tag_of(Operand::Copy(proj(&key, Proj::Field(1))));
            let undefined = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
            let has = Rvalue::Binary(BinOp::Ne, tag, undefined);
            let has = self.rvalue_temp(Ty::Bool, has);
            let flagged = self.cx.presence_slot(ty, i).is_some();
            flags.extend(flagged.then(|| has.clone()));
            if i < KEYS {
                self.place_in_order(&key, i, has.clone(), word);
            }
            let Some(val) = (!self.cx.is_unit(fty)).then(|| next_val.next()).flatten() else {
                ops.push(unit());
                continue;
            };
            let (some, none, read) = (self.new_block(), self.new_block(), self.new_block());
            let next = self.new_block();
            let optional = self.field_may_lack(ty, i);
            let byte = self.byte_at(uses, i);
            self.branch(has, some, none);
            // Without the key: absent, or left empty for a literal that doesn't read it so.
            self.switch_to(none);
            if optional {
                self.absent_into(fty, &val);
                self.goto(next);
            } else {
                let of = Place::local(bits[(i / WORD) as usize]);
                let bit = cint(1 << (i % WORD), Ty::U64);
                let or = Rvalue::Binary(BinOp::BitOr, Operand::Copy(of.clone()), bit);
                self.assign(of, or);
                let must = cint(READ.into(), Ty::U8);
                let must = Rvalue::Binary(BinOp::Eq, byte.clone(), must);
                let must = self.rvalue_temp(Ty::Bool, must);
                self.branch(must, read, next);
            }
            self.switch_to(some);
            let unread = cint(UNREAD.into(), Ty::U8);
            let unread = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, byte, unread));
            // A function that copies all fields of the object may take it (spread_run.rs).
            let empty = match self.copies_field(ty, i) {
                true => self.new_block(),
                false => next,
            };
            self.branch(unread, empty, read);
            if empty != next {
                self.switch_to(empty);
                self.absent_into(fty, &val);
                self.goto(next);
            }
            self.switch_to(read);
            let v = self.share_value(Operand::Copy(value), any);
            let tmp = Place::local(self.copy_to_temp(v, avt));
            match self.cx.cell_field(ty, i) {
                // Held out of line: a new cell holding the value.
                Some((cell, inner)) => {
                    let v = self.any_unbox_kept_if(&tmp, inner, |_| kept.clone());
                    if !self.dead() {
                        let obj = self.alloc_object_raw(cell);
                        let fp = self.field_place(&obj, cell, 0);
                        self.store(fp, v);
                        self.assign(val.clone(), Rvalue::Use(Operand::Copy(obj)));
                    }
                }
                None => {
                    let v = self.any_unbox_kept_if(&tmp, fty, |_| kept.clone());
                    if !self.dead() {
                        self.assign(val.clone(), Rvalue::Use(v));
                    }
                }
            }
            if !self.dead() {
                self.goto(next);
            }
            self.switch_to(next);
            ops.push(Operand::Copy(val));
        }
        ops.extend(flags);
        let to = proj(&Place::local(order), Proj::Deref(Ty::U64));
        self.assign(to, Rvalue::Use(Operand::Copy(Place::local(word))));
        let to = proj(&Place::local(lacks), Proj::Deref(bits_ty));
        for (w, l) in bits.into_iter().enumerate() {
            let to = Self::lacks_word(&to, bits_ty, w as u32);
            self.assign(to, Rvalue::Use(Operand::Copy(Place::local(l))));
        }
        // Takes the values over.
        let v = self.build_agg(ty, ops);
        let n = self.cx.adt_field_tys(ty).len() as i128;
        self.spread_entries(&v, (fields, &list), 2 * n, ty);
        self.scopes.pop();
        self.terminate(Terminator::Return(v));
        vals
    }

    /// The new object `v` of type `ty` given the keys its type lacks (extra_keys.rs), where the
    /// `list` at `fields` goes on after its first `n` elements: all the entries follow then.
    fn spread_entries(
        &mut self,
        v: &Operand,
        (fields, list): (vir::Local, &Place),
        n: i128,
        ty: TyId,
    ) {
        let Some(slot) = self.cx.extras_slot(ty) else {
            return;
        };
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(list, Proj::Field(1)))),
        );
        let more = Rvalue::Binary(BinOp::Gt, len, cint(n, Ty::U64));
        let more = self.rvalue_temp(Ty::Bool, more);
        let (take, done) = (self.new_block(), self.new_block());
        self.branch(more, take, done);
        self.switch_to(take);
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let own = self.own_names(ty);
        let names = ty::Array::<ty::Str>::arg(self.array_arg(&own, sa));
        let any = self.cx.any_ty();
        let anys = self.cx.intern(TyKind::Array(any));
        let entries = self.deref_param(fields, anys);
        let entries = ty::Array::<ty::Any>::arg(self.array_arg(&entries, anys));
        self.push_scope(ScopeKind::Block);
        let from = ty::U64::arg(cint(n, Ty::U64));
        let e = hooks::extra_entries(self, Construct::ExtraKeys, entries, from, names)
            .emit(self)
            .op();
        self.pop_scope();
        self.drop_glue(own, sa);
        let at = self.place_of(v.clone(), ty);
        let at = proj(&self.content(&at, ty), Proj::Field(slot));
        self.assign(at, Rvalue::Use(e));
        self.goto(done);
        self.switch_to(done);
    }

    /// The field `i`, where the proxy `has` it, into the key order `word` at the place the number
    /// in the `any` at `key` says: the number of keys in bits 0 to 3, then their indices.
    fn place_in_order(&mut self, key: &Place, i: u32, has: Operand, word: vir::Local) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let (yes, next) = (self.new_block(), self.new_block());
        self.branch(has, yes, next);
        self.switch_to(yes);
        let n = self.share_value(Operand::Copy(key.clone()), any);
        let n = Place::local(self.copy_to_temp(n, avt));
        let u64_ = self.cx.intern(TyKind::Int(hir::IntTy::U64));
        let n = self.any_unbox(&n, any, u64_);
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(n));
        let four = Rvalue::Binary(BinOp::Mul, n, cint(4, Ty::U64));
        let four = self.rvalue_temp(Ty::U64, four);
        let at = Rvalue::Binary(BinOp::Add, four, cint(4, Ty::U64));
        let at = self.rvalue_temp(Ty::U64, at);
        let bits = Rvalue::Binary(BinOp::Shl, cint(i.into(), Ty::U64), at);
        let bits = self.rvalue_temp(Ty::U64, bits);
        let word = Place::local(word);
        let with = Rvalue::Binary(BinOp::BitOr, Operand::Copy(word.clone()), bits);
        let with = self.rvalue_temp(Ty::U64, with);
        // One more.
        self.assign(word, Rvalue::Binary(BinOp::Add, with, cint(1, Ty::U64)));
        self.goto(next);
        self.switch_to(next);
    }

    /// May field `index` of a `ty` be missing: is it optional, or held out of line?
    fn field_may_lack(&mut self, ty: TyId, index: u32) -> bool {
        let Some((d, _)) = self.plain_adt(ty) else {
            return false;
        };
        let f = &self.cx.adt_def(d).fields[index as usize];
        f.optional || f.cell
    }

    /// An absent optional field of type `fty`, into `val`.
    fn absent_into(&mut self, fty: TyId, val: &Place) {
        let none = match self.cx.hir.any_impl().filter(|_| self.cx.is_dynamic(fty)) {
            Some(imp) => self.dynamic_undefined_moved(imp, fty),
            None => self.none_value(fty),
        };
        self.assign(val.clone(), Rvalue::Use(none));
    }

    /// Byte `i` at the pointer `p`.
    fn byte_at(&mut self, p: vir::Local, i: u32) -> Operand {
        let p = Operand::Copy(Place::local(p));
        let at = Rvalue::Binary(BinOp::PtrAdd, p, cint(i.into(), Ty::I64));
        let at = self.rvalue_temp(Ty::Ptr, at);
        let at = self.operand_place(at, Ty::Ptr);
        self.rvalue_temp(
            Ty::U8,
            Rvalue::Use(Operand::Copy(proj(&at, Proj::Deref(Ty::U8)))),
        )
    }
}
