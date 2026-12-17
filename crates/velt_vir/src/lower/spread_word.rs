//! The key order word of an object a spread literal builds (`{ ...a, k: v }`), when its type's
//! objects each carry their own (velt_sema `key_order`, #1593): sema notes the literal's plan,
//! the keys in the order the literal adds them (`key_order::SPREAD_PLAN`, in
//! `Program::literal_orders`), and the word follows it at run time. A source's keys come in the
//! order its object lists them (its word, or its type's order), each only when the source has
//! it; a key added again keeps the place it was added at, as in JavaScript; the keys never added
//! come last in declaration order. The sources are read before the literal's fields move them.

use velt_sema::hir::{self, DefId, ExprKind as H, TyId, TyKind};
use velt_sema::key_order::{plan_parts, PlanPart};

use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// Is `e` a place reading it twice reads the same (a variable or a field of one)?
fn place(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Local(..) => true,
        H::Field { base, .. } => place(base),
        _ => false,
    }
}

impl FnLower<'_, '_> {
    /// The read of field `j` of a spread source in `e`, the value of a spread literal's
    /// field (a spread source's field, maybe shared, converted or under a presence test): its
    /// base, when it is a place.
    fn source_read<'e>(&mut self, e: &'e hir::Expr, j: u32) -> Option<&'e hir::Expr> {
        match &e.kind {
            H::Field { base, index, .. } => {
                let bt = self.sub(base.ty);
                // An object (the source's type, or the twin lowering gives a read-only one).
                let object = matches!(self.cx.kind(bt), TyKind::Adt(..));
                match *index == j && object && place(base) {
                    true => Some(base),
                    false => self.source_read(base, j),
                }
            }
            H::Call { args, .. } => args.iter().find_map(|a| self.source_read(a, j)),
            H::Cast(x) | H::WrapSome(x) | H::UnwrapSome(x, _) | H::Upcast(x) => {
                self.source_read(x, j)
            }
            H::ToDyn { expr, .. } => self.source_read(expr, j),
            H::If { cond, then, els } => (self.source_read(cond, j))
                .or_else(|| self.source_read(then, j))
                .or_else(|| self.source_read(els, j)),
            H::Block(b) => b.value.as_deref().and_then(|v| self.source_read(v, j)),
            _ => None,
        }
    }

    /// The word of an object of `ty` the spread literal with plan `plan` (after the marker)
    /// builds from `fields` (module docs), computed before the fields are consumed.
    pub(super) fn spread_word(&mut self, plan: &[u32], fields: &[hir::Expr], ty: TyId) -> Operand {
        let n = self.cx.adt_field_tys(ty).len() as u32;
        let mut parts = plan_parts(plan).peekable();
        // A first source that gives every key, each in its own place and none optional
        // (`{ ...t, k: v }` of `t`'s type): its word is the result's.
        let mut first = None;
        if let Some(PlanPart::Source {
            def,
            local,
            path,
            pairs,
        }) = parts.peek()
        {
            first = self.source_base((*def, *local, path), pairs, fields, n);
            if let Some(w) = first.as_ref().and_then(|f| self.whole_word(f, n)) {
                return w;
            }
        }
        let words = self.word_start();
        for part in parts {
            match part {
                PlanPart::Key(i) if i < n => self.place_key(words, cint(i.into(), Ty::U64), None),
                PlanPart::Key(_) => {}
                PlanPart::Source {
                    def,
                    local,
                    path,
                    pairs,
                } => {
                    let base = match first.take() {
                        Some(f) => Some(f),
                        None => self.source_base((def, local, path), pairs, fields, n),
                    };
                    match base {
                        Some((bp, st, pairs)) if self.cx.proxiable(st) => {
                            self.place_source_or_view(words, &bp, (st, def), &pairs)
                        }
                        Some((bp, st, pairs)) => self.place_source(words, &bp, st, &pairs),
                        // Not found: its keys in its type's order, each as if present.
                        None => {
                            for j in self.static_order(def) {
                                for p in pairs.iter().filter(|p| p[1] == j && p[0] < n) {
                                    self.place_key(words, cint(p[0].into(), Ty::U64), None);
                                }
                            }
                        }
                    }
                }
            }
        }
        self.word_end(words, n)
    }

    /// The place and type of a spread source of type `def` (at variable `local` and `path`,
    /// else the base of a read of it in `fields`) and its `pairs` (index in the result, index
    /// in the source) for that type, the result having `n` fields.
    fn source_base(
        &mut self,
        (def, local, path): (DefId, u32, &[[u32; 2]]),
        pairs: &[[u32; 2]],
        fields: &[hir::Expr],
        n: u32,
    ) -> Option<(Place, TyId, Vec<[u32; 2]>)> {
        let pairs: Vec<[u32; 2]> = pairs.iter().copied().filter(|p| p[0] < n).collect();
        let var = match self.source_local(local, path) {
            Some(e) if self.same_fields(e.ty, def) => Some(e),
            _ => None,
        };
        let base = var.as_ref().or_else(|| {
            (pairs.iter()).find_map(|p| self.source_read(fields.get(p[0] as usize)?, p[1]))
        })?;
        // A source reached through a value that may be a view (`w.t` of a view `w`): its place
        // can't be read in place, so its keys come in its type's order (the caller's "not found").
        if self.through_view(base) {
            return None;
        }
        let st = self.sub(base.ty);
        let bp = self.place_expr(base);
        if self.dead() {
            return None;
        }
        let pairs = self.source_pairs(def, st, pairs);
        Some((bp, st, pairs))
    }

    /// Is `e` a field read whose path goes through a value whose type may be a view (a tagged
    /// proxy, which `field_place` can't read in place)?
    fn through_view(&mut self, e: &hir::Expr) -> bool {
        let mut x = e;
        while let H::Field { base, .. } = &x.kind {
            let bt = self.sub(base.ty);
            if self.cx.proxiable(bt) {
                return true;
            }
            x = base;
        }
        false
    }

    /// The word of the source `(bp, st, pairs)` when it is the whole result's (`n` fields): it
    /// gives every field at the same index, none optional, and carries a word.
    fn whole_word(
        &mut self,
        (bp, st, pairs): &(Place, TyId, Vec<[u32; 2]>),
        n: u32,
    ) -> Option<Operand> {
        let TyKind::Adt(sd, _) = self.cx.kind(*st) else {
            return None;
        };
        let fields = &self.cx.adt_def(sd).fields;
        let whole = fields.len() == n as usize
            && pairs.len() == n as usize
            && pairs.iter().all(|p| p[0] == p[1])
            && fields.iter().all(|f| !f.optional);
        if !whole {
            return None;
        }
        if !self.cx.proxiable(*st) {
            let wp = self.order_place(bp, *st)?;
            return Some(self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp))));
        }
        self.cx.order_slot(*st)?;
        // A source that may be a view (a tagged proxy): a view's keys come from its object
        // (`place_view_keys`), anything else gives its own word.
        // The common way (see `place_source_or_view`): main's read.
        if self.view_escape.is_some_and(|e| e.2) {
            let wp = self.order_place(bp, *st)?;
            return Some(self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp))));
        }
        let out = self.temp(Ty::U64);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(bp.clone())));
        let tagged = self.proxy_tagged(p.clone());
        let (view, own, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(tagged, view, own);
        self.switch_to(view);
        let words = self.word_start();
        self.place_view_keys(words, p, (*st, sd), pairs);
        let w = self.word_end(words, n);
        self.assign(Place::local(out), Rvalue::Use(w));
        self.goto(done);
        self.switch_to(own);
        let wp = self.order_place(bp, *st)?;
        self.assign(Place::local(out), Rvalue::Use(Operand::Copy(wp)));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(Place::local(out)))
    }

    /// The word of an object of `ty` a spread of values known per instantiation builds
    /// (`{ ...t, k: v }` in a generic body, spread_object.rs): each part's keys in the order its
    /// object lists them, a key added again keeping its first place.
    pub(super) fn parts_word(&mut self, parts: &[(Place, TyId)], ty: TyId) -> Operand {
        let n = self.cx.adt_field_tys(ty).len() as u32;
        let TyKind::Adt(rd, _) = self.cx.kind(ty) else {
            return cint(0, Ty::U64);
        };
        let names: Vec<String> = (self.cx.adt_def(rd).fields.iter())
            .map(|f| f.name.clone())
            .collect();
        let words = self.word_start();
        for (place, st) in parts {
            let TyKind::Adt(sd, _) = self.cx.kind(*st) else {
                continue;
            };
            let pairs: Vec<[u32; 2]> = (self.cx.adt_def(sd).fields.iter().enumerate())
                .filter_map(|(j, f)| {
                    let i = names.iter().position(|x| *x == f.name)?;
                    Some([i as u32, j as u32])
                })
                .collect();
            self.place_source(words, place, *st, &pairs);
        }
        self.word_end(words, n)
    }

    /// A word being built: `out` gathers nibbles from bit 4 on, `at` is the next one's shift,
    /// `seen` the fields placed.
    fn word_start(&mut self) -> (vir::Local, vir::Local, vir::Local) {
        let (out, at, seen) = (self.temp(Ty::U64), self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(at), Rvalue::Use(cint(4, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        (out, at, seen)
    }

    /// The word, the `n` fields never placed after the others in declaration order.
    fn word_end(&mut self, words: (vir::Local, vir::Local, vir::Local), n: u32) -> Operand {
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, cint(n.into(), Ty::U64), |lw, i| {
            lw.place_key(words, i, None)
        });
        let o = Operand::Copy(Place::local(words.0));
        self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitOr, o, cint(n.into(), Ty::U64)),
        )
    }

    /// Is `t` source type `d`, or its read-only twin (the same field names)?
    fn same_fields(&mut self, t: TyId, d: DefId) -> bool {
        let t = self.sub(t);
        let TyKind::Adt(sd, _) = self.cx.kind(t) else {
            return false;
        };
        let hir::Def::Adt(a) = self.cx.hir.def(d) else {
            return false;
        };
        let fields = &self.cx.adt_def(sd).fields;
        sd == d
            || (fields.len() == a.fields.len()
                && (a.fields.iter()).all(|f| fields.iter().any(|g| g.name == f.name)))
    }

    /// `pairs` (index in the result, index in a source of type `d`) for the source's type at
    /// lowering, `st` (a read-only twin lists its fields in an order of its own): each source
    /// field found by name.
    fn source_pairs(&self, d: DefId, st: TyId, pairs: Vec<[u32; 2]>) -> Vec<[u32; 2]> {
        let TyKind::Adt(sd, _) = self.cx.kind(st) else {
            return pairs;
        };
        if sd == d {
            return pairs;
        }
        let hir::Def::Adt(a) = self.cx.hir.def(d) else {
            return pairs;
        };
        let fields = &self.cx.adt_def(sd).fields;
        (pairs.into_iter())
            .filter_map(|[i, j]| {
                let name = &a.fields.get(j as usize)?.name;
                let k = fields.iter().position(|f| f.name == *name)?;
                Some([i, k as u32])
            })
            .collect()
    }

    /// The keys of a source at `bp` of type `st` (`pairs`: index in the result, index in the
    /// source), in the order its object lists them, each only while the source has it.
    /// `place_source` of a source whose type may be held as a view of an object of another
    /// layout (a tagged proxy, #4705): its fields and word are not this type's to read in place,
    /// so a view gives the keys its object has, in that object's order (`Proxy[PROXY_KEYS]`, as
    /// `Object.keys` reads it), and any other object its own (#5018).
    fn place_source_or_view(
        &mut self,
        words: (vir::Local, vir::Local, vir::Local),
        bp: &Place,
        (st, def): (TyId, DefId),
        pairs: &[[u32; 2]],
    ) {
        // Building the literal the common way (adt.rs `spread_lit`): main's reads, whose tag
        // tests (`proxy_guard`) send a view to the literal's other way of building it.
        if self.view_escape.is_some_and(|e| e.2) {
            return self.place_source(words, bp, st, pairs);
        }
        // That other way: a view's keys from its object, anything else's its own.
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(bp.clone())));
        let tagged = self.proxy_tagged(p.clone());
        let (view, own, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(tagged, view, own);
        self.switch_to(view);
        self.place_view_keys(words, p, (st, def), pairs);
        self.goto(done);
        self.switch_to(own);
        self.place_source(words, bp, st, pairs);
        self.goto(done);
        self.switch_to(done);
    }

    /// The keys of the view `p` (a tagged proxy) of a source of type `st` (definition `def`):
    /// each name its object lists, in its order, placed when it names a field the source gives.
    /// Without the proxy's keys method, its type's order, each as if present.
    fn place_view_keys(
        &mut self,
        words: (vir::Local, vir::Local, vir::Local),
        p: Operand,
        (st, _def): (TyId, DefId),
        pairs: &[[u32; 2]],
    ) {
        // Out of line, rare (`Glue::ViewKeys`): the view's keys as `st`'s field indices.
        let f = self
            .cx
            .func(super::Work::Glue(super::glue::Glue::ViewKeys, st));
        let w = Place::local(self.temp(Ty::U64));
        self.call(vir::Callee::Func(f), vec![p], Some(w.clone()), false);
        // `map`: the result's index of each source field (a nibble each, 15 for none).
        let mut map = u64::MAX;
        for p in pairs.iter().filter(|p| p[0] < 15 && p[1] < 15) {
            map &= !(15 << (4 * p[1]));
            map |= u64::from(p[0]) << (4 * p[1]);
        }
        let wv = Operand::Copy(w);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, wv.clone(), cint(15, Ty::U64)),
        );
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, n, |lw, kv| {
            let four = cint(4, Ty::U64);
            let sh = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, kv, four.clone()));
            let sh = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, sh, four.clone()));
            let j = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shr, wv.clone(), sh));
            let j = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, j, cint(15, Ty::U64)));
            let jsh = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, j, four));
            let mapv = cint(map as i128, Ty::U64);
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shr, mapv, jsh));
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, i, cint(15, Ty::U64)));
            let some = lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Ne, i.clone(), cint(15, Ty::U64)),
            );
            lw.place_key(words, i, Some(some));
        });
    }

    /// `Glue::ViewKeys` of the object type `st`: the keys the object a view (the tagged pointer
    /// `p`) holds lists, in its order (`Proxy[PROXY_KEYS]`, as `Object.keys` reads them), as a
    /// word of `st`'s field indices: the count in bits 0..4, the `k`-th key's index at bit
    /// `4 + 4k` (key_order_word.rs). Keys that name no field of `st` are left out.
    pub(super) fn view_keys_body(&mut self, p: vir::Local, st: TyId) {
        self.push_scope(super::ScopeKind::Block);
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        let u = self.proxy_untag(Operand::Copy(Place::local(p)));
        let pty = self.cx.proxy_class_ty();
        let data = self.copy_to_temp(u, Ty::Ptr);
        let key = velt_common::std_key!(proxy_keys);
        let names: Vec<(u32, String)> = match self.cx.kind(st) {
            TyKind::Adt(sd, _) => (self.cx.adt_def(sd).fields.iter().enumerate())
                .filter(|(j, _)| *j < 15)
                .map(|(j, f)| (j as u32, f.name.clone()))
                .collect(),
            _ => vec![],
        };
        if let Some(keys) = self.proxy_invoke_typed(key, data, pty) {
            let str_ = self.cx.str_ty();
            let sa = self.cx.intern(TyKind::Array(str_));
            let svt = self.cx.ty(sa);
            let kp = Place::local(self.temp(svt));
            self.move_into(keys, &kp);
            let arr = self.content(&kp, sa);
            let len = Operand::Copy(super::operand::proj(&arr, vir::Proj::Field(1)));
            let k = self.temp(Ty::U64);
            self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
            self.count_loop(k, len, |lw, kv| {
                let ep = lw.elem_place(&arr, kv, str_);
                let ea = lw.addr(ep);
                for (j, name) in &names {
                    let lit = lw.str_lit(name);
                    let la = lw.operand_addr(lit, Ty::Agg(vir::STR_AGG));
                    let same = lw.str_eq(ea.clone(), la);
                    let (yes, no) = (lw.new_block(), lw.new_block());
                    lw.branch(same, yes, no);
                    lw.switch_to(yes);
                    // out |= j << (4 + 4 * count); count += 1
                    let o = Operand::Copy(Place::local(out));
                    let c = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(BinOp::BitAnd, o.clone(), cint(15, Ty::U64)),
                    );
                    let sh =
                        lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, c, cint(4, Ty::U64)));
                    let sh =
                        lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, sh, cint(4, Ty::U64)));
                    let jw = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(BinOp::Shl, cint((*j).into(), Ty::U64), sh),
                    );
                    let o = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, o, jw));
                    let o =
                        lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, o, cint(1, Ty::U64)));
                    lw.assign(Place::local(out), Rvalue::Use(o));
                    lw.goto(no);
                    lw.switch_to(no);
                }
            });
            self.drop_glue(kp, sa);
        }
        self.pop_scope();
        self.terminate(vir::Terminator::Return(Operand::Copy(Place::local(out))));
    }

    fn place_source(
        &mut self,
        words: (vir::Local, vir::Local, vir::Local),
        bp: &Place,
        st: TyId,
        pairs: &[[u32; 2]],
    ) {
        // Whether the source has each optional field it gives, read before the fields move.
        let mut has: Vec<(u32, Option<Operand>)> = vec![];
        for p in pairs {
            if has.iter().any(|(j, _)| *j == p[1]) {
                continue;
            }
            let optional = matches!(self.cx.kind(st), TyKind::Adt(sd, _)
                if self.cx.adt_def(sd).fields.get(p[1] as usize).is_some_and(|f| f.optional));
            let present = match optional {
                true => {
                    let t = self.cx.member_ty(st, p[1]);
                    let fp = self.field_place(bp, st, p[1]);
                    let v = self.field_present(&fp, st, p[1], t);
                    Some(self.rvalue_temp(Ty::Bool, Rvalue::Use(v)))
                }
                false => None,
            };
            has.push((p[1], present));
        }
        match self.order_place(bp, st) {
            // Its own word: the keys in its order, at run time, in one loop: `map` holds the
            // result's index of each source field (a nibble each, 15 for none), `mask` a bit for
            // each field the source gives now.
            Some(wp) => {
                let mut map = u64::MAX;
                for p in pairs.iter().filter(|p| p[0] < 15 && p[1] < 15) {
                    map &= !(15 << (4 * p[1]));
                    map |= u64::from(p[0]) << (4 * p[1]);
                }
                let fixed = (has.iter())
                    .filter(|(j, h)| h.is_none() && *j < 15)
                    .fold(0u64, |m, (j, _)| m | (1 << j));
                let mask = self.temp(Ty::U64);
                self.assign(Place::local(mask), Rvalue::Use(cint(fixed.into(), Ty::U64)));
                for (j, h) in &has {
                    let Some(present) = h.clone().filter(|_| *j < 15) else {
                        continue;
                    };
                    let bit = self.rvalue_temp(Ty::U64, Rvalue::Cast(present, Ty::U64));
                    let bit = self.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(BinOp::Shl, bit, cint((*j).into(), Ty::U64)),
                    );
                    let m = Operand::Copy(Place::local(mask));
                    let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, m, bit));
                    self.assign(Place::local(mask), Rvalue::Use(m));
                }
                let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp)));
                let rest = self.temp(Ty::U64);
                self.assign(
                    Place::local(rest),
                    Rvalue::Binary(BinOp::UShr, w.clone(), cint(4, Ty::U64)),
                );
                let k = self.temp(Ty::U64);
                self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
                let count =
                    self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(15, Ty::U64)));
                self.count_loop(k, count, |lw, _| {
                    let r = Operand::Copy(Place::local(rest));
                    let j = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(BinOp::BitAnd, r.clone(), cint(15, Ty::U64)),
                    );
                    let shifted =
                        lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, r, cint(4, Ty::U64)));
                    lw.assign(Place::local(rest), Rvalue::Use(shifted));
                    let m = Operand::Copy(Place::local(mask));
                    let bit = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, m, j.clone()));
                    let bit = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(BinOp::BitAnd, bit, cint(1, Ty::U64)),
                    );
                    let given =
                        lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)));
                    let (hit, next) = (lw.new_block(), lw.new_block());
                    lw.branch(given, hit, next);
                    lw.switch_to(hit);
                    let shift =
                        lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, j, cint(2, Ty::U64)));
                    let at = cint(i128::from(map), Ty::U64);
                    let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, at, shift));
                    let i = lw
                        .rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, i, cint(15, Ty::U64)));
                    lw.place_key(words, i, None);
                    lw.goto(next);
                    lw.switch_to(next);
                });
            }
            // Its type's order.
            None => {
                let TyKind::Adt(sd, _) = self.cx.kind(st) else {
                    return;
                };
                for j in self.static_order(sd) {
                    for p in pairs.iter().filter(|p| p[1] == j) {
                        let present = has.iter().find(|(x, _)| *x == j).and_then(|h| h.1.clone());
                        self.place_key(words, cint(p[0].into(), Ty::U64), present);
                    }
                }
            }
        }
    }

    /// The source at variable `local` (`key_order::NO_LOCAL` when it is none) and the steps
    /// `path` takes from it (sema's `SourceAt`): a
    /// field as sema saw it, found here by name, or an array element at the index in a variable.
    /// Two sources of one type (`{ ...p1, ...p2 }`, `{ ...xs[0], ...xs[1] }`) are told apart by
    /// it, as the literal's fields read only the last one's keys.
    fn source_local(&mut self, local: u32, path: &[[u32; 2]]) -> Option<hir::Expr> {
        use velt_sema::key_order::STEP_INDEX;
        let mut e = self.local_read(local)?;
        for &[d, j] in path {
            let bt = self.sub(e.ty);
            let (kind, ty) = match d {
                STEP_INDEX => {
                    let TyKind::Array(elem) = self.cx.kind(bt) else {
                        return None;
                    };
                    let index = Box::new(self.local_read(j)?);
                    let base = Box::new(e);
                    let mode = hir::UseMode::Borrow;
                    (H::Index { base, index, mode }, elem)
                }
                _ => {
                    let hir::Def::Adt(a) = self.cx.hir.def(DefId(d)) else {
                        return None;
                    };
                    let name = a.fields.get(j as usize)?.name.clone();
                    let TyKind::Adt(bd, _) = self.cx.kind(bt) else {
                        return None;
                    };
                    let fields = &self.cx.adt_def(bd).fields;
                    let k = fields.iter().position(|f| f.name == *name)? as u32;
                    let ty = self.cx.member_ty(bt, k);
                    let mode = hir::UseMode::Borrow;
                    let kind = H::Field {
                        base: Box::new(e),
                        index: k,
                        mode,
                    };
                    (kind, ty)
                }
            };
            e = self.synthetic(kind, ty);
        }
        let t = self.sub(e.ty);
        matches!(self.cx.kind(t), TyKind::Adt(..)).then_some(e)
    }

    /// A read of variable `local`, when it has storage.
    fn local_read(&mut self, local: u32) -> Option<hir::Expr> {
        let info = self.info.get(local as usize)?;
        info.vir?;
        let ty = info.ty;
        let kind = H::Local(hir::LocalId(local), hir::UseMode::Borrow);
        Some(self.synthetic(kind, ty))
    }

    /// An expression lowering makes, of type `ty`.
    fn synthetic(&self, kind: H, ty: TyId) -> hir::Expr {
        let span = velt_common::Span::default();
        hir::Expr { kind, ty, span }
    }

    /// The field indices of `d` in the order its objects list their keys when they share one
    /// order: the type's (key_order.rs), else the declaration's.
    fn static_order(&mut self, d: DefId) -> Vec<u32> {
        let n = match self.cx.hir.def(d) {
            hir::Def::Adt(a) => a.fields.len() as u32,
            _ => 0,
        };
        self.cx
            .key_order(d)
            .filter(|o| o.len() == n as usize)
            .unwrap_or_else(|| (0..n).collect())
    }

    /// Field index `i` goes next in the word (`out`, `at`, `seen`) unless placed already, or
    /// unless `present` says the key is not there.
    fn place_key(
        &mut self,
        (out, at, seen): (vir::Local, vir::Local, vir::Local),
        i: Operand,
        present: Option<Operand>,
    ) {
        let done = self.new_block();
        if let Some(p) = present {
            let go = self.new_block();
            self.branch(p, go, done);
            self.switch_to(go);
        }
        let sv = Operand::Copy(Place::local(seen));
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Shl, cint(1, Ty::U64), i.clone()),
        );
        let m = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, sv.clone(), bit.clone()),
        );
        let new = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, m, cint(0, Ty::U64)));
        let add = self.new_block();
        self.branch(new, add, done);
        self.switch_to(add);
        self.or_nibble(out, at, i);
        let s = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, sv, bit));
        self.assign(Place::local(seen), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(done);
    }
}
