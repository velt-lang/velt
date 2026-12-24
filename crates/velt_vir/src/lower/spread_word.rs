//! The key order word of an object a spread literal builds (`{ ...a, k: v }`), when its type's
//! objects each carry their own (velt_sema `key_order`, #1593): sema notes the literal's plan,
//! the keys in the order the literal adds them (`key_order::SPREAD_PLAN`, in
//! `Program::literal_orders`), and the word follows it at run time. A source's keys come in the
//! order its object lists them (its word, or its type's order), each only when the source has
//! it; a key added again keeps the place it was added at, as in JavaScript; the keys never added
//! come last in declaration order. The sources are read before the literal's fields move them.

use velt_sema::hir::{self, DefId, ExprKind as H, TyId, TyKind};
use velt_sema::key_order::{plan_parts, PlanPart, STEP_INDEX, STEP_SOME};

use super::{cint, ice, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// A word being built.
#[derive(Clone, Copy)]
struct Words {
    out: vir::Local,
    /// The shift of the next nibble of a word gathered from nothing ([`FnLower::word_start`]);
    /// `None`: `out` lists every key from the start, those not placed yet anywhere, as nothing
    /// lists a key an object lacks ([`FnLower::word_from`]). A key placed moves last.
    at: Option<vir::Local>,
    /// A bit for each key placed.
    seen: vir::Local,
}

/// A source's place and type, and its pairs: index in the result, index in the source.
type SourcePlace = (Place, TyId, Vec<[u32; 2]>);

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

    /// The word of the object of `ty` the literal at `at` makes from others (`spread`): a spread's
    /// from its plan, a converted object's from the object it is.
    pub(super) fn made_word(
        &mut self,
        at: velt_common::Span,
        spread: Option<&hir::spread_lit::SpreadLit>,
        fields: &[hir::Expr],
        ty: TyId,
    ) -> Option<Operand> {
        let sources = spread.map_or(&[][..], |s| &s.sources);
        if let Some(path) = spread.and_then(|s| s.copied.as_deref()) {
            let path: Vec<[u32; 2]> = path.iter().map(|&(d, i)| [d.0, i]).collect();
            let source = self.source_local(sources, 0, &path)?;
            let place = self.place_expr(&source);
            let st = self.sub(source.ty);
            if self.dead() {
                return None;
            }
            if !self.cx.proxiable(st) || self.cx.ty(st) != Ty::Ptr {
                return Some(self.converted_word(place, st, ty));
            }
            // A proxy or a view has no word to read: the keys as declared.
            let n = self.cx.adt_field_tys(ty).len().min(15) as u64;
            let declared = (0..n).fold(n, |w, i| w | i << (4 + 4 * i));
            let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
            let out = self.temp(Ty::U64);
            self.proxy_split(
                &ptr,
                |lw, _| {
                    let w = cint(declared.into(), Ty::U64);
                    lw.assign(Place::local(out), Rvalue::Use(w));
                },
                |lw| {
                    let w = lw.converted_word(place, st, ty);
                    lw.assign(Place::local(out), Rvalue::Use(w));
                },
            );
            return Some(Operand::Copy(Place::local(out)));
        }
        let plan = self.cx.spread_plan(at)?;
        Some(self.spread_word((&plan, sources), fields, ty))
    }

    /// The word of an object of `ty` made from the one at `place`, of type `st`: the object's own
    /// where both types have the same keys in the same places (`Partial<P>` of a `P`), with the
    /// keys it lacks where they are, as nothing lists those; else gathered from it.
    fn converted_word(&mut self, place: Place, st: TyId, ty: TyId) -> Operand {
        let (TyKind::Adt(sd, _), TyKind::Adt(d, _)) = (self.cx.kind(st), self.cx.kind(ty)) else {
            return self.parts_word(&[(place, st)], ty);
        };
        let (from, to) = (&self.cx.adt_def(sd).fields, &self.cx.adt_def(d).fields);
        let same = from.len() == to.len() && from.iter().zip(to).all(|(f, g)| f.name == g.name);
        match self.order_place(&place, st).filter(|_| same) {
            Some(word) => self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(word))),
            None => self.parts_word(&[(place, st)], ty),
        }
    }

    /// The word of an object of `ty` the spread literal with plan `plan` (after the marker)
    /// builds from `fields` (module docs), computed before the fields are consumed.
    /// `sources`: the variables the plan names by index (`SpreadLit::sources`).
    pub(super) fn spread_word(
        &mut self,
        (plan, sources): (&[u32], &[hir::LocalId]),
        fields: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        let n = self.cx.adt_field_tys(ty).len() as u32;
        let parts: Vec<PlanPart> = plan_parts(plan).collect();
        if parts.iter().any(|p| matches!(p, PlanPart::Proxy { .. })) {
            return self.proxy_word(&parts, sources, fields, n);
        }
        self.parts_order(&parts, sources, fields, n)
    }

    /// The word where a source may be a proxy: with none, as without them, where it can be the
    /// constant the types give; else gathered at run time.
    fn proxy_word(
        &mut self,
        parts: &[PlanPart],
        sources: &[hir::LocalId],
        fields: &[hir::Expr],
        n: u32,
    ) -> Operand {
        let out = self.temp(Ty::U64);
        let (some, done) = (self.new_block(), self.new_block());
        for p in parts {
            if let PlanPart::Proxy { proxy, .. } = p {
                if let Some((is, _)) = self.proxy_vars(sources, *proxy, *proxy) {
                    let next = self.new_block();
                    self.branch(Operand::Copy(is), some, next);
                    self.switch_to(next);
                }
            }
        }
        let plain: Vec<PlanPart> = (parts.iter())
            .filter(|p| !matches!(p, PlanPart::Proxy { .. }))
            .copied()
            .collect();
        let w = match self.known_word(&plain, sources, fields, n) {
            Some(w) => cint(w.into(), Ty::U64),
            None => self.parts_order(&plain, sources, fields, n),
        };
        self.assign(Place::local(out), Rvalue::Use(w));
        self.goto(done);
        self.switch_to(some);
        let words = self.word_start();
        self.place_parts(words, parts, sources, None, fields, n);
        let w = self.word_end(words, n);
        self.assign(Place::local(out), Rvalue::Use(w));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(out))
    }

    /// The word of `parts`, no source a proxy, where it is the same for every value: each source
    /// lists its keys in its type's order, and has them all.
    fn known_word(
        &mut self,
        parts: &[PlanPart],
        sources: &[hir::LocalId],
        fields: &[hir::Expr],
        n: u32,
    ) -> Option<u64> {
        if n > 15 {
            return None;
        }
        let mut order: Vec<u32> = vec![];
        for part in parts {
            match *part {
                PlanPart::Key(i) => order.push(i),
                PlanPart::Proxy { .. } => return None,
                PlanPart::Source {
                    def,
                    local,
                    path,
                    pairs,
                } => {
                    // A source that may be missing gives no keys then.
                    if path.iter().any(|s| s[0] == STEP_SOME) {
                        return None;
                    }
                    let base = self.source_base((def, local, path), sources, pairs, fields, n);
                    let Some((_, st, pairs)) = base else {
                        // Not found: in its type's order, each as if present (`place_parts`).
                        for j in self.static_order(def) {
                            order.extend(pairs.iter().filter(|p| p[1] == j).map(|p| p[0]));
                        }
                        continue;
                    };
                    let TyKind::Adt(sd, _) = self.cx.kind(st) else {
                        return None;
                    };
                    let given = &self.cx.adt_def(sd).fields;
                    let sure = (pairs.iter())
                        .all(|p| given.get(p[1] as usize).is_some_and(|f| !f.optional));
                    if !sure || self.cx.order_slot(st).is_some() || self.cx.is_class(st) {
                        return None;
                    }
                    for j in self.static_order(sd) {
                        order.extend(pairs.iter().filter(|p| p[1] == j).map(|p| p[0]));
                    }
                }
            }
        }
        order.extend(0..n);
        let (mut word, mut at, mut seen) = (u64::from(n), 4, 0u32);
        for i in order.into_iter().filter(|i| *i < n) {
            if seen & (1 << i) == 0 {
                seen |= 1 << i;
                word |= u64::from(i) << at;
                at += 4;
            }
        }
        Some(word)
    }

    /// The word of `parts`, gathered at run time.
    fn parts_order(
        &mut self,
        parts: &[PlanPart],
        sources: &[hir::LocalId],
        fields: &[hir::Expr],
        n: u32,
    ) -> Operand {
        // A first source that gives every key, each in its own place and none optional
        // (`{ ...t, k: v }` of `t`'s type): its word is the result's.
        let mut first = None;
        if let Some(PlanPart::Source {
            def,
            local,
            path,
            pairs,
        }) = parts.first()
        {
            if !path.iter().any(|s| s[0] == STEP_SOME) {
                first = self.source_base((*def, *local, path), sources, pairs, fields, n);
            }
            if let Some(w) = first.as_ref().and_then(|f| self.whole_word(f, n)) {
                return w;
            }
        }
        if let Some(words) = first.as_ref().and_then(|f| self.word_from(f, n)) {
            self.place_parts(words, &parts[1..], sources, None, fields, n);
            return Operand::Copy(Place::local(words.out));
        }
        let words = self.word_start();
        self.place_parts(words, parts, sources, first, fields, n);
        self.word_end(words, n)
    }

    /// The keys of a plan's `parts` next in the word, `first` the first part's source.
    fn place_parts(
        &mut self,
        words: Words,
        mut parts: &[PlanPart],
        sources: &[hir::LocalId],
        mut first: Option<SourcePlace>,
        fields: &[hir::Expr],
        n: u32,
    ) {
        while let [part, rest @ ..] = parts {
            parts = rest;
            match *part {
                PlanPart::Key(i) if i < n => self.place_key(words, cint(i.into(), Ty::U64), None),
                PlanPart::Key(_) => {}
                PlanPart::Source {
                    def,
                    local,
                    path,
                    pairs,
                } => {
                    // A source that may be missing gives its keys only while it is there.
                    let missing = self.source_missing(sources, local, path);
                    let base = match first.take() {
                        Some(f) => Some(f),
                        None => self.source_base((def, local, path), sources, pairs, fields, n),
                    };
                    match base {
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
                    if let Some(next) = missing {
                        self.goto(next);
                        self.switch_to(next);
                    }
                }
                PlanPart::Proxy {
                    proxy,
                    word,
                    parts: count,
                    indices,
                } => {
                    let (plain, after) = rest.split_at(count.min(rest.len()));
                    parts = after;
                    let Some((proxy, word)) = self.proxy_vars(sources, proxy, word) else {
                        self.place_parts(words, plain, sources, None, fields, n);
                        continue;
                    };
                    let (is, not, done) = (self.new_block(), self.new_block(), self.new_block());
                    self.branch(Operand::Copy(proxy), is, not);
                    self.switch_to(is);
                    let mut map = u64::MAX;
                    for (j, i) in indices
                        .iter()
                        .enumerate()
                        .filter(|(j, i)| *j < 15 && **i < n)
                    {
                        map &= !(15 << (4 * j));
                        map |= u64::from(*i) << (4 * j);
                    }
                    self.place_word(words, word, map, None);
                    self.goto(done);
                    self.switch_to(not);
                    self.place_parts(words, plain, sources, None, fields, n);
                    self.goto(done);
                    self.switch_to(done);
                }
            }
        }
    }

    /// For a spread source read from an option (`key_order::STEP_SOME`): goes on where the option
    /// holds an object, and gives the block to go to from there and where it holds none.
    fn source_missing(
        &mut self,
        sources: &[hir::LocalId],
        local: u32,
        path: &[[u32; 2]],
    ) -> Option<vir::BlockId> {
        let at = path.iter().rposition(|s| s[0] == STEP_SOME)?;
        let option = self.source_place(sources, local, &path[..at])?;
        let ty = self.sub(option.ty);
        let p = self.place_expr(&option);
        if self.dead() {
            return None;
        }
        let there = self.option_present(&p, ty);
        let (some, next) = (self.new_block(), self.new_block());
        self.branch(there, some, next);
        self.switch_to(some);
        Some(next)
    }

    /// The place and type of a spread source of type `def` (at variable `local` and `path`,
    /// else the base of a read of it in `fields`) and its `pairs` (index in the result, index
    /// in the source) for that type, the result having `n` fields.
    fn source_base(
        &mut self,
        (def, local, path): (DefId, u32, &[[u32; 2]]),
        sources: &[hir::LocalId],
        pairs: &[[u32; 2]],
        fields: &[hir::Expr],
        n: u32,
    ) -> Option<SourcePlace> {
        let pairs: Vec<[u32; 2]> = pairs.iter().copied().filter(|p| p[0] < n).collect();
        let var = match self.source_local(sources, local, path) {
            Some(e) if self.same_fields(e.ty, def) => Some(e),
            _ => None,
        };
        let base = var.as_ref().or_else(|| {
            (pairs.iter()).find_map(|p| self.source_read(fields.get(p[0] as usize)?, p[1]))
        })?;
        let st = self.sub(base.ty);
        let bp = self.place_expr(base);
        if self.dead() {
            return None;
        }
        let pairs = self.source_pairs(def, st, pairs);
        Some((bp, st, pairs))
    }

    /// The word of the source `(bp, st, pairs)` when it is the whole result's (`n` fields): it
    /// gives every field at the same index, none optional, and carries a word.
    fn whole_word(&mut self, (bp, st, pairs): &SourcePlace, n: u32) -> Option<Operand> {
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
        let wp = self.source_order(bp, *st)?;
        Some(self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp))))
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

    /// A word starting as the one of the first source `(bp, st, pairs)`, where that gives its
    /// fields at the same index in the result, whose other fields (of `n`) come after them, and
    /// carries a word: its keys come first, as it lists them, and only those another source or
    /// the literal adds are placed after them.
    fn word_from(&mut self, (bp, st, pairs): &SourcePlace, n: u32) -> Option<Words> {
        let TyKind::Adt(sd, _) = self.cx.kind(*st) else {
            return None;
        };
        let given = self.cx.adt_def(sd).fields.len() as u32;
        let same = given <= n
            && n <= 15
            && pairs.len() == given as usize
            && pairs.iter().all(|p| p[0] == p[1]);
        if !same || self.cx.is_class(*st) {
            return None;
        }
        let wp = self.source_order(bp, *st)?;
        let has = self.keys_given(bp, *st, pairs);
        let seen = self.keys_mask(&has);
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(Operand::Copy(wp)));
        if given < n {
            // The count is the low nibble: `given` to `n`, and the result's own fields last.
            let more = (given..n).fold(0u64, |w, i| w | u64::from(i) << (4 + 4 * i));
            let more = cint((more | u64::from(given ^ n)).into(), Ty::U64);
            let o = Operand::Copy(Place::local(out));
            self.assign(Place::local(out), Rvalue::Binary(BinOp::BitXor, o, more));
        }
        Some(Words {
            out,
            at: None,
            seen,
        })
    }

    /// A word being built: `out` gathers nibbles from bit 4 on, `at` is the next one's shift,
    /// `seen` the fields placed.
    fn word_start(&mut self) -> Words {
        let (out, at, seen) = (self.temp(Ty::U64), self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(at), Rvalue::Use(cint(4, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        Words {
            out,
            at: Some(at),
            seen,
        }
    }

    /// The word, the `n` fields never placed after the others in declaration order.
    fn word_end(&mut self, words: Words, n: u32) -> Operand {
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, cint(n.into(), Ty::U64), |lw, i| {
            lw.place_key(words, i, None)
        });
        let o = Operand::Copy(Place::local(words.out));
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

    /// The fields a source at `bp` of type `st` gives (`pairs`), and for an optional one whether
    /// the source has it, read before the fields move.
    fn keys_given(
        &mut self,
        bp: &Place,
        st: TyId,
        pairs: &[[u32; 2]],
    ) -> Vec<(u32, Option<Operand>)> {
        let mut has: Vec<(u32, Option<Operand>)> = vec![];
        for p in pairs {
            if has.iter().any(|(j, _)| *j == p[1]) {
                continue;
            }
            let optional = matches!(self.cx.kind(st), TyKind::Adt(sd, _)
                if self.cx.adt_def(sd).fields.get(p[1] as usize).is_some_and(|f| f.optional));
            let present = match optional {
                true => Some(match self.held_present(bp, p[1]) {
                    Some(held) => held,
                    None => self.spread_has(bp, st, p[1]),
                }),
                false => None,
            };
            has.push((p[1], present));
        }
        has
    }

    /// A bit for each field of `has` ([`Self::keys_given`]) the source gives now.
    fn keys_mask(&mut self, has: &[(u32, Option<Operand>)]) -> vir::Local {
        let fixed = (has.iter())
            .filter(|(j, h)| h.is_none() && *j < 15)
            .fold(0u64, |m, (j, _)| m | (1 << j));
        let mask = self.temp(Ty::U64);
        self.assign(Place::local(mask), Rvalue::Use(cint(fixed.into(), Ty::U64)));
        for (j, h) in has {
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
        mask
    }

    /// The keys of a source at `bp` of type `st` (`pairs`: index in the result, index in the
    /// source), in the order its object lists them, each only while the source has it.
    fn place_source(&mut self, words: Words, bp: &Place, st: TyId, pairs: &[[u32; 2]]) {
        let has = self.keys_given(bp, st, pairs);
        // A class object: its keys as its word lists them, a declared field only while it is
        // there (class_order.rs).
        if let Some(wp) = self.class_word_place(bp, st) {
            let items: Vec<(u32, u32)> = has.iter().map(|(j, _)| (*j, *j)).collect();
            let refs: Vec<&(u32, u32)> = items.iter().collect();
            self.class_each_key(wp, st, &refs, &mut |lw, &j| {
                for p in pairs.iter().filter(|p| p[1] == j) {
                    lw.place_key(words, cint(p[0].into(), Ty::U64), None);
                }
            });
            return;
        }
        match self.source_order(bp, st) {
            // Its own word: the keys in its order, at run time, in one loop: `map` holds the
            // result's index of each source field (a nibble each, 15 for none), `mask` a bit for
            // each field the source gives now.
            Some(wp) => {
                let mut map = u64::MAX;
                for p in pairs.iter().filter(|p| p[0] < 15 && p[1] < 15) {
                    map &= !(15 << (4 * p[1]));
                    map |= u64::from(p[0]) << (4 * p[1]);
                }
                let mask = self.keys_mask(&has);
                if words.at.is_none() && pairs.iter().all(|p| p[0] == p[1] && p[0] < 15) {
                    return self.place_new(words, wp, mask);
                }
                self.place_word(words, wp, map, Some(mask));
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

    /// The keys in `mask` not placed yet moved last in a word that lists them all
    /// ([`Words::at`]), in the order of the object's own word at `wp`, whose fields have the
    /// result's indices: most often there are none, or one or two.
    fn place_new(&mut self, words: Words, wp: Place, mask: vir::Local) {
        let copy = |l| Operand::Copy(Place::local(l));
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp)));
        let mut op = |b, x: Operand, y: Operand| self.rvalue_temp(Ty::U64, Rvalue::Binary(b, x, y));
        let both = op(BinOp::BitOr, copy(words.seen), copy(mask));
        let more = op(BinOp::BitXor, both.clone(), copy(words.seen));
        let (new, rest) = (self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(new), Rvalue::Use(more));
        self.assign(Place::local(rest), Rvalue::Use(w));
        self.assign(Place::local(words.seen), Rvalue::Use(both));
        let (head, body, add, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.goto(head);
        self.switch_to(head);
        let left = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, copy(new), cint(0, Ty::U64)),
        );
        self.branch(left, body, done);
        self.switch_to(body);
        let mut op = |b, x: Operand, y: Operand| self.rvalue_temp(Ty::U64, Rvalue::Binary(b, x, y));
        let next = op(BinOp::UShr, copy(rest), cint(4, Ty::U64));
        let i = op(BinOp::BitAnd, next.clone(), cint(15, Ty::U64));
        let bit = op(BinOp::Shl, cint(1, Ty::U64), i.clone());
        let hit = op(BinOp::BitAnd, copy(new), bit.clone());
        self.assign(Place::local(rest), Rvalue::Use(next));
        let hit = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, hit, cint(0, Ty::U64)));
        self.branch(hit, add, head);
        self.switch_to(add);
        let w = self.moved_last(copy(words.out), i);
        self.assign(Place::local(words.out), Rvalue::Use(w));
        self.assign(
            Place::local(new),
            Rvalue::Binary(BinOp::BitXor, copy(new), bit),
        );
        self.goto(head);
        self.switch_to(done);
    }

    /// The keys of an object next in the result's word, in the order of the object's own word at
    /// `wp`: `map` holds the result's index of each of its fields (a nibble each, 15 for none),
    /// `mask` a bit for each field it gives (none: the fields `map` names).
    fn place_word(&mut self, words: Words, wp: Place, map: u64, mask: Option<vir::Local>) {
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp)));
        let rest = self.temp(Ty::U64);
        self.assign(
            Place::local(rest),
            Rvalue::Binary(BinOp::UShr, w.clone(), cint(4, Ty::U64)),
        );
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let count = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(15, Ty::U64)));
        self.count_loop(k, count, |lw, _| {
            let r = Operand::Copy(Place::local(rest));
            let j = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, r.clone(), cint(15, Ty::U64)),
            );
            let shifted = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, r, cint(4, Ty::U64)));
            lw.assign(Place::local(rest), Rvalue::Use(shifted));
            // Past a key the object doesn't give now, or of none of the result's fields.
            let next = mask.map(|mask| {
                let m = Operand::Copy(Place::local(mask));
                let bit = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, m, j.clone()));
                let one = cint(1, Ty::U64);
                let bit = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, bit, one));
                let ne = Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64));
                let given = lw.rvalue_temp(Ty::Bool, ne);
                let (hit, next) = (lw.new_block(), lw.new_block());
                lw.branch(given, hit, next);
                lw.switch_to(hit);
                next
            });
            let shift = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, j, cint(2, Ty::U64)));
            let at = cint(i128::from(map), Ty::U64);
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, at, shift));
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, i, cint(15, Ty::U64)));
            let next = next.unwrap_or_else(|| {
                let ne = Rvalue::Binary(BinOp::Ne, i.clone(), cint(15, Ty::U64));
                let named = lw.rvalue_temp(Ty::Bool, ne);
                let (hit, next) = (lw.new_block(), lw.new_block());
                lw.branch(named, hit, next);
                lw.switch_to(hit);
                next
            });
            lw.place_key(words, i, None);
            lw.goto(next);
            lw.switch_to(next);
        });
    }

    /// The source at variable `sources[local]` (`key_order::NO_LOCAL` when it is none) and the steps
    /// `path` takes from it (sema's `SourceAt`): a
    /// field as sema saw it, found here by name, or an array element at the index in a variable.
    /// Two sources of one type (`{ ...p1, ...p2 }`, `{ ...xs[0], ...xs[1] }`) are told apart by
    /// it, as the literal's fields read only the last one's keys.
    fn source_local(
        &mut self,
        sources: &[hir::LocalId],
        local: u32,
        path: &[[u32; 2]],
    ) -> Option<hir::Expr> {
        let e = self.source_place(sources, local, path)?;
        let t = self.sub(e.ty);
        matches!(self.cx.kind(t), TyKind::Adt(..)).then_some(e)
    }

    /// The place at the steps `path` from variable `sources[local]` ([`Self::source_local`]), of any
    /// type.
    fn source_place(
        &mut self,
        sources: &[hir::LocalId],
        local: u32,
        path: &[[u32; 2]],
    ) -> Option<hir::Expr> {
        let mut e = self.source_var(sources, local)?;
        for &[d, j] in path {
            let bt = self.sub(e.ty);
            let (kind, ty) = match d {
                STEP_SOME => {
                    let TyKind::Option(held, _) = self.cx.kind(bt) else {
                        return None;
                    };
                    (H::UnwrapSome(Box::new(e), hir::UseMode::Borrow), held)
                }
                STEP_INDEX => {
                    let TyKind::Array(elem) = self.cx.kind(bt) else {
                        return None;
                    };
                    let index = Box::new(self.source_var(sources, j)?);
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
        Some(e)
    }

    /// Whether a plan's source is a proxy and the order of its entries, from its variables
    /// `proxy` and `word` (indices in `sources`): one that may hold an object made of them says both
    /// (spread_source.rs). `None`: it can't be a proxy.
    fn proxy_vars(
        &mut self,
        sources: &[hir::LocalId],
        proxy: u32,
        word: u32,
    ) -> Option<(Place, Place)> {
        let local = *sources.get(proxy as usize)?;
        if self.is_source_var(local) {
            return self.made_source(local);
        }
        let vars = [proxy, word].map(|v| self.source_var(sources, v));
        let [Some(proxy), Some(word)] = vars else {
            ice("a spread plan's variable without storage");
        };
        Some((self.place_expr(&proxy), self.place_expr(&word)))
    }

    /// A read of variable `sources[at]`, when it has storage.
    fn source_var(&mut self, sources: &[hir::LocalId], at: u32) -> Option<hir::Expr> {
        self.local_read(*sources.get(at as usize)?)
    }

    /// A read of variable `local`, when it has storage.
    fn local_read(&mut self, local: hir::LocalId) -> Option<hir::Expr> {
        let info = self.info.get(local.0 as usize)?;
        info.vir?;
        let ty = info.ty;
        let kind = H::Local(local, hir::UseMode::Borrow);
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
    fn place_key(&mut self, words: Words, i: Operand, present: Option<Operand>) {
        let Words { out, at, seen } = words;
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
        match at {
            Some(at) => self.or_nibble(out, at, i),
            None => {
                let w = self.moved_last(Operand::Copy(Place::local(out)), i);
                self.assign(Place::local(out), Rvalue::Use(w));
            }
        }
        let s = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, sv, bit));
        self.assign(Place::local(seen), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(done);
    }
}
