//! Reads of a class field that may hold nothing (`hir::Program::unset_fields`, #4082): a
//! constructor let `this` escape before assigning it, so code may read it while its slot is
//! still empty, where JavaScript reads `undefined`. Every value read of such a field (`field_expr`),
//! each one a place is formed through (`a.box.v`, `place.rs` `place_expr_with`) and each
//! destructuring of it (`pattern.rs`) tests the slot (its first word is zero, as
//! `Intrinsic::FieldUnset` tests it) and stops with the `TypeError` Node throws there, named as
//! written: `Cannot read properties of undefined (reading 'v')` where a member of it is read or a
//! method of it called, `a.f is not a function` where it is called, else `a.f is read before the
//! constructor assigns it`. A store to the field (`unset_exempt`) isn't a read. A field of a type
//! parameter is tested only where it is instantiated with one of the slot types
//! ([`FnLower::unset_slot_ty`]: a class, a `Map`, a function, an interface, `object`, `Function`).
//! A union with a member of such a type (`Box | string`) starts as that member with an empty
//! slot, which no value is ([`FnLower::unset_member`], #4191).

use velt_sema::hir::{self, TyId, TyKind, UseMode};

use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// How the value of a tested read is used, as its parent's lowering records it for the read
/// lowered next (`FnLower::unset_use`).
#[derive(Clone, Debug)]
pub(super) enum UnsetUse {
    /// A member of it is read, or a method of it called: the member's name.
    Member(String),
    /// It is called.
    Call,
    /// An element of it is read at an index that is not a constant.
    Element,
    /// A member or element of it is written: the member's name.
    Set(String),
    /// It is iterated (`for (.. of a.f)`).
    Iterate,
    /// It is destructured by elements (`const [x] = a.f`).
    Destructure,
}

impl FnLower<'_, '_> {
    /// `base.index` as a value, with its slot tested when the field may hold nothing (module
    /// docs).
    pub(super) fn field_expr(&mut self, base: &hir::Expr, index: u32, mode: UseMode) -> Operand {
        // A `[X, ...A]` instantiated as a union of tuples: from the member it holds.
        if let Some(v) = self.tuple_rest_union_field(base, index, mode) {
            return v;
        }
        if let Some(v) = self.tuple_rest_array_field(base, index, mode) {
            return v;
        }
        let bty = self.sub(base.ty);
        let tested = self.unset_read_tested(base, bty, index);
        // The message before this read's use of its base, and the base's own reads' uses, are
        // recorded over it.
        let msg = tested.then(|| self.unset_message(base, bty, index));
        // A member of a tested field read through this one (`a.box.v`).
        if self.unset_tested_base(base) {
            let member = self.unset_field_name(bty, index);
            self.note_unset_use(base, UnsetUse::Member(member));
        }
        let v = self.field_expr_untested(base, index, mode);
        if let (Some(msg), Operand::Copy(p)) = (msg, &v) {
            let fty = self.cx.member_ty(bty, index);
            self.test_unset(p.clone(), fty, &msg);
        }
        v
    }

    /// Whether the read `base.index` of a `bty` value is tested. A field of a type of #4298 is
    /// tested where its use dereferences the value, as Node throws there and an unset slot holds
    /// no object to read: with Node's text where the use is recorded (a member or element of it
    /// read or written, a method called, iterated, destructured: `unset_used`), else with the
    /// generic text (`... is read before the constructor assigns it`) where the lowering of the
    /// use reads through it (`unset_derefed`: `await`, destructuring with a default, a rest or a
    /// nested pattern, a call's result converted to `any`, printed or formatted). Every other
    /// read passes its value on untested, as an unset field passes `undefined` on: an argument,
    /// a variable's initializer or assigned value, a returned value, a value stored into a field
    /// or an element, a comparison, a branch of `?:`, a statement of its own.
    pub(super) fn unset_read_tested(&mut self, base: &hir::Expr, bty: TyId, index: u32) -> bool {
        self.unset_tested(bty, index) && {
            let fty = self.cx.member_ty(bty, index);
            // A field holding the `undefined` box isn't: every use of an array that may be the
            // box tests it (undefined_array.rs).
            if self.cx.may_be_undefined_array(fty) {
                return false;
            }
            self.unset_stops(fty) || self.unset_used(base, index) || self.unset_derefed(base, index)
        }
    }

    /// Records that the read `e` lowered next is one whose use reads through its value
    /// (`unset_read_tested`), past a share or a cast.
    pub(super) fn note_unset_deref(&mut self, e: &hir::Expr) {
        if self.cx.hir.unset_fields().is_empty() {
            return;
        }
        let mut e = e;
        loop {
            match &e.kind {
                hir::ExprKind::Call {
                    callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                    args,
                } if args.len() == 1 => e = &args[0],
                hir::ExprKind::Cast(x) => e = x,
                _ => break,
            }
        }
        if let hir::ExprKind::Field { base, index, .. } = &e.kind {
            self.unset_deref = Some((base.span, *index));
        }
    }

    /// `note_unset_deref` for the initializer `init` of a variable that destructuring or a
    /// default holds its value in (`#d2`, `<default>`), whose reads then use it as an object;
    /// a variable the source declares just holds the value.
    pub(super) fn note_let_deref(&mut self, local: hir::LocalId, init: &hir::Expr) {
        if self.cx.hir.unset_fields().is_empty() {
            return;
        }
        // A local lowering has no VIR local for (one a closure's frame holds) has no name here.
        let vir = self.info.get(local.0 as usize).and_then(|i| i.vir);
        let name = vir.and_then(|v| self.locals.get(v.0 as usize)?.name.as_deref());
        if name.is_some_and(|n| n.starts_with(['#', '<'])) {
            self.note_unset_deref(init);
        }
    }

    /// Whether the read `base.index` was recorded as one whose use reads through its value
    /// (`note_unset_deref`).
    pub(super) fn unset_derefed(&self, base: &hir::Expr, index: u32) -> bool {
        matches!(self.unset_deref, Some((s, i)) if s == base.span && i == index)
    }

    /// Whether field `index` of a `bty` value is one whose reads are tested here.
    pub(super) fn unset_tested(&mut self, bty: TyId, index: u32) -> bool {
        if self.cx.hir.unset_fields().is_empty() {
            return false;
        }
        let TyKind::Adt(d, _) = self.cx.kind(bty) else {
            return false;
        };
        if !self.cx.hir.unset_fields().contains(&(d, index)) {
            return false;
        }
        let fty = self.cx.member_ty(bty, index);
        self.unset_slot_ty(fty) || self.unset_member(fty).is_some()
    }

    /// Is `t` a type whose set value never has 0 in its first word, so a zero there is a slot a
    /// constructor left unset: a class instance, a `Map`, a function, or an interface value
    /// that holds an object or a box (an interface, `object`, `Function`; sema `dyn_slot`, #4273),
    /// not `any` or `unknown`, which may hold a primitive there.
    /// Does every typed read of an unset field of slot type `t` stop (#4111, #4273): a class
    /// instance, a `Map`, a function or an interface value? A field of the other slot types
    /// (#4298: a boxed array, a tuple or object type holding a pointer, a promise, a symbol, a
    /// shared cell) stops only where its value is used as an object; glue reads it as
    /// `undefined` (`when_unset`).
    pub(super) fn unset_stops(&mut self, t: TyId) -> bool {
        if self.cx.is_class(t) {
            return true;
        }
        match self.cx.kind(t) {
            TyKind::Map(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            TyKind::Dyn(..) => self.unset_slot_ty(t),
            _ => self.unset_member(t).is_some(),
        }
    }

    /// The member of the union `t` (its index and type) that an unset field of type `t` starts as,
    /// its slot empty: the first of a slot type (`unset_slot_ty`). `None` for a union without one,
    /// whose zero is a value (`""` of `string | number`), and for any other type.
    pub(super) fn unset_member(&mut self, t: TyId) -> Option<(u32, TyId)> {
        if !self.cx.is_union(t) {
            return None;
        }
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return None;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        (0..n).find_map(|v| match self.cx.variant_tys(t, v)[..] {
            [p] if self.unset_slot_ty(p) => Some((v, p)),
            _ => None,
        })
    }

    pub(super) fn unset_slot_ty(&mut self, t: TyId) -> bool {
        if self.cx.is_class(t) {
            return true;
        }
        // A boxed value (an array, an object type) is the pointer to its box (#4285).
        if self.cx.boxed(t) {
            return true;
        }
        match self.cx.kind(t) {
            TyKind::Map(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            TyKind::Promise(..) | TyKind::Symbol | TyKind::Shared(_) => true,
            // An inline tuple or object type holding one (at any position or depth): that
            // part's slot tells (`slot_part`).
            TyKind::Tuple(_) | TyKind::Adt(..) => self.slot_part(t).is_some(),
            TyKind::Dyn(d, _) => {
                let hir = self.cx.hir;
                let any = hir.any_impl().map(|i| hir.imp(i).iface);
                Some(d) != any && Some(d) != hir.unknown()
            }
            _ => false,
        }
    }

    /// The `TypeError` of a read of `base.index` that found the slot empty, by the use its
    /// parent recorded for it (`note_unset_use`).
    pub(super) fn unset_message(&mut self, base: &hir::Expr, bty: TyId, index: u32) -> String {
        let field = self.unset_field_name(bty, index);
        // Kept for a second lowering of the same read (a frozen path's), which the span names.
        let used = match &self.unset_use {
            Some((s, i, u)) if *s == base.span && *i == index => Some(u.clone()),
            _ => None,
        };
        match &used {
            Some(UnsetUse::Member(m)) => {
                return format!("TypeError: Cannot read properties of undefined (reading '{m}')")
            }
            // Node names the index's value, which isn't known here.
            Some(UnsetUse::Element) => {
                return "TypeError: Cannot read properties of undefined".to_string()
            }
            Some(UnsetUse::Set(m)) => {
                return format!("TypeError: Cannot set properties of undefined (setting '{m}')")
            }
            Some(UnsetUse::Destructure) => {
                return "TypeError: undefined is not iterable (cannot read property \
                    Symbol(Symbol.iterator))"
                    .to_string()
            }
            _ => {}
        }
        let path = match self.narrowed_path_name(base) {
            Some(root) => format!("{root}.{field}"),
            None => format!("(intermediate value).{field}"),
        };
        match used {
            Some(UnsetUse::Call) => format!("TypeError: {path} is not a function"),
            Some(UnsetUse::Iterate) => format!("TypeError: {path} is not iterable"),
            _ => format!("TypeError: {path} is read before the constructor assigns it"),
        }
    }

    /// The message of a destructuring of field `index` of a `ty` value that found it empty.
    pub(super) fn unset_bound_message(&mut self, ty: TyId, index: u32) -> String {
        let field = self.unset_field_name(ty, index);
        let class = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) => a.name.rsplit("::").next().unwrap_or("").to_string(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        format!("TypeError: {class}.{field} is read before the constructor assigns it")
    }

    /// The object `obj` whose member `place` an assignment holds, at `bp`, before its value runs
    /// (assign_target.rs `pin_target`): tested first, as forming the place would test it, where
    /// `obj` reads a field a constructor may leave unset (holding it counts it).
    pub(super) fn test_pinned(&mut self, place: &hir::Expr, obj: &hir::Expr, bp: &Place) {
        // From the held object down its path to the first field that may be unset (`x.f` of
        // `x.f.a.b = v`), with the place of each: `bp` holds `obj`, and each field of an object
        // is one `Field` past the object's pointer (`Deref`), or past the inline value.
        let (mut cur, mut at, mut child) = (obj, bp.clone(), place);
        let (base, bty, index) = loop {
            let hir::ExprKind::Field { base, index, .. } = &cur.kind else {
                return;
            };
            let bty = self.sub(base.ty);
            if self.unset_tested(bty, *index) {
                break (base, bty, *index);
            }
            if !matches!(at.proj.pop(), Some(Proj::Field(_))) {
                return;
            }
            if matches!(at.proj.last(), Some(Proj::Deref(_))) {
                at.proj.pop();
            }
            (child, cur) = (cur, base);
        };
        // Node names what it does with the field's value: sets the target's member when the
        // field holds the target, else reads the next member on the way.
        if let hir::ExprKind::Field {
            base: pb,
            index: pi,
            ..
        } = &child.kind
        {
            if std::ptr::eq(pb.as_ref(), cur) {
                let cty = self.sub(cur.ty);
                self.note_member_use(cur, cty, *pi, std::ptr::eq(child, place));
            }
        }
        if self.unset_read_tested(base, bty, index) {
            let msg = self.unset_message(base, bty, index);
            let fty = self.cx.member_ty(bty, index);
            self.test_unset(at, fty, &msg);
        }
    }

    /// Records that member `index` of `base` (a `bty` value) is read through it, or written
    /// where `set`, where `base` is a field read.
    pub(super) fn note_member_use(&mut self, base: &hir::Expr, bty: TyId, index: u32, set: bool) {
        if self.unset_tested_base(base) {
            let member = self.unset_field_name(bty, index);
            let u = match set {
                true => UnsetUse::Set(member),
                false => UnsetUse::Member(member),
            };
            self.note_unset_use(base, u);
        }
    }

    /// Before `init`, a read of a field a constructor may leave unset (an object type holding a
    /// pointer: `slot_part`), is destructured by `fields`: Node's `Cannot destructure property 'a'
    /// of 'x.f' as it is undefined.` where its slot holds nothing.
    pub(super) fn test_destructured(&mut self, init: &hir::Expr, fields: &[(u32, hir::Pat)]) {
        let (Some(&(first, _)), true) = (fields.first(), self.unset_soft_read(init)) else {
            return;
        };
        let Some(name) = self.narrowed_path_name(init) else {
            // Through a call's result: read where it is destructured, tested there.
            return self.note_unset_deref(init);
        };
        let t = self.sub(init.ty);
        let field = self.unset_field_name(t, first);
        let msg = format!(
            "TypeError: Cannot destructure property '{field}' of '{name}' as it is undefined."
        );
        let p = self.place_expr(init);
        self.test_unset(p, t, &msg);
    }

    /// Is `cond` `fieldLeftUnset(x.f)` of a field whose reads aren't tested, or `mayBeUndefined(e)`
    /// of a type that never holds the `undefined` box (undefined_array.rs), a constant `false`?
    pub(super) fn never_left_unset(&mut self, cond: &hir::Expr) -> bool {
        // `a ? true : b` (sema maybe_undefined.rs `or_undefined_test`): when neither holds.
        if let hir::ExprKind::If { cond: a, then, els } = &cond.kind {
            return matches!(then.kind, hir::ExprKind::Lit(hir::Lit::Bool(true)))
                && self.never_left_unset(a)
                && self.never_left_unset(els);
        }
        if let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::MayBeUndefined),
            args,
        } = &cond.kind
        {
            return args.first().is_some_and(|a| self.never_undefined(a));
        }
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldLeftUnset),
            args,
        } = &cond.kind
        else {
            return false;
        };
        let Some(hir::ExprKind::Field { base, index, .. }) =
            args.first().map(|a| &unshared(a).kind)
        else {
            return false;
        };
        let bty = self.sub(base.ty);
        !self.unset_slot(bty, *index)
    }

    /// Whether `x` is a field read whose use is worth recording (any program with tested
    /// fields).
    pub(super) fn unset_tested_base(&self, x: &hir::Expr) -> bool {
        matches!(x.kind, hir::ExprKind::Field { .. }) && !self.cx.hir.unset_fields().is_empty()
    }

    pub(super) fn unset_field_name(&mut self, ty: TyId, index: u32) -> String {
        match self.cx.kind(ty) {
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) => {
                    (a.fields.get(index as usize)).map_or(String::new(), |f| f.name.clone())
                }
                _ => String::new(),
            },
            // A tuple's element is named by its index, as JavaScript names it (`a.f[1]`).
            TyKind::Tuple(_) => index.to_string(),
            _ => String::new(),
        }
    }

    /// Whether the use recorded for the read `base.index` (`note_unset_use`) needs its value.
    pub(super) fn unset_used(&self, base: &hir::Expr, index: u32) -> bool {
        matches!(&self.unset_use, Some((s, i, _)) if *s == base.span && *i == index)
    }

    /// Records that an element of the read `base` is read, or written (`set`), at `index`
    /// (`a.f[0]`).
    pub(super) fn note_index_use(&mut self, base: &hir::Expr, index: &hir::Expr, set: bool) {
        if !self.unset_tested_base(base) {
            return;
        }
        let key = match &index.kind {
            hir::ExprKind::Lit(hir::Lit::Int(n)) => Some(n.to_string()),
            hir::ExprKind::Lit(hir::Lit::Float(f)) if f.fract() == 0.0 => Some(format!("{f}")),
            hir::ExprKind::Lit(hir::Lit::Str(s)) => Some(s.to_string()),
            _ => None,
        };
        let u = match (key, set) {
            (Some(k), true) => UnsetUse::Set(k),
            (Some(k), false) => UnsetUse::Member(k),
            (None, _) => UnsetUse::Element,
        };
        self.note_unset_use(base, u);
    }

    /// Records that intrinsic `i` uses its receiver `recv` (`a.f.push(1)`, `a.f.length`), named
    /// as JavaScript names the member.
    pub(super) fn note_intrinsic_use(&mut self, i: hir::Intrinsic, recv: &hir::Expr) {
        use hir::Intrinsic as I;
        if !self.unset_tested_base(recv) {
            return;
        }
        let name = match i {
            I::ArrayLen | I::StrLen => "length",
            I::ArrayPush => "push",
            I::ArrayPop => "pop",
            I::StrAt => "at",
            I::StrCharCodeAt => "charCodeAt",
            // An array's own operations std code calls on it.
            I::ArraySwap
            | I::ArrayRemove
            | I::ArrayTruncate
            | I::ArrayClearPair
            | I::ArrayMove
            | I::ArraySetLen
            | I::ArrayReserve
            | I::ArrayRotateRight
            | I::ArrayRotateLeft
            | I::ArraySwapNested => "length",
            _ => return,
        };
        self.note_unset_use(recv, UnsetUse::Member(name.to_string()));
    }

    /// Records that the read `x` lowered next is used as `u` (for its message), when it is a
    /// field read.
    pub(super) fn note_unset_use(&mut self, x: &hir::Expr, u: UnsetUse) {
        if self.cx.hir.unset_fields().is_empty() {
            return;
        }
        // The read itself, also where it is shared into the use (`p.then(f)` takes it).
        let x = match &x.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => x,
        };
        if let hir::ExprKind::Field { base, index, .. } = &x.kind {
            self.unset_use = Some((base.span, *index, u));
        }
    }

    /// Records how a call uses a field read as its callee (`a.f()`) or its receiver
    /// (`a.box.m()`), for its message.
    pub(super) fn note_call_use(&mut self, callee: &hir::Callee, args: &[hir::Expr]) {
        if self.cx.hir.unset_fields().is_empty() {
            return;
        }
        // A method of an interface field (`a.shape.area()`, #4273): named by the interface.
        if let (hir::Callee::Dyn { slot, .. }, Some(recv)) = (callee, args.first()) {
            let t = self.sub(recv.ty);
            if let TyKind::Dyn(i, _) = self.cx.kind(t) {
                if let hir::Def::Interface(idef) = self.cx.hir.def(i) {
                    if let Some(m) = idef.methods.get(*slot as usize) {
                        let name = m.name.clone();
                        self.note_unset_use(recv, UnsetUse::Member(name));
                    }
                }
            }
            return;
        }
        // `p.then(f)` is std's `promiseThen(p, f)` (and `promiseThenAsync`, `promiseCatch`, ...).
        if let (hir::Callee::Def(d, _), Some(recv)) = (callee, args.first()) {
            if let hir::Def::Fn(f) = self.cx.hir.def(*d) {
                let promise = promise_method(&f.name);
                if let (None, Some(m)) = (f.self_ty, promise) {
                    return self.note_unset_use(recv, UnsetUse::Member(m.to_string()));
                }
            }
        }
        let method = match callee {
            hir::Callee::Indirect(f) => return self.note_unset_use(f, UnsetUse::Call),
            hir::Callee::Def(d, _) => match self.cx.hir.def(*d) {
                hir::Def::Fn(f) if f.self_ty.is_some() => Some(*d),
                _ => None,
            },
            hir::Callee::Virtual { slot } => args.first().and_then(|a| {
                let t = self.sub(a.ty);
                match self.cx.kind(t) {
                    TyKind::Adt(c, _) => match self.cx.hir.def(c) {
                        hir::Def::Adt(ad) => ad.vtable.get(*slot as usize).copied(),
                        _ => None,
                    },
                    _ => None,
                }
            }),
            _ => None,
        };
        let (Some(m), Some(mut recv)) = (method, args.first()) else {
            return;
        };
        // An inherited method's receiver is the field read, upcast to the method's class.
        while let hir::ExprKind::Upcast(x) = &recv.kind {
            recv = x;
        }
        let hir::Def::Fn(f) = self.cx.hir.def(m) else {
            return;
        };
        let name = f.name.rsplit(['.', ':']).next().unwrap_or("").to_string();
        self.note_unset_use(recv, UnsetUse::Member(name));
    }

    /// Whether field `index` of a `ty` value is one whose slot may hold nothing
    /// (`unset_tested`), for the generated code that walks or copies fields.
    pub(super) fn unset_slot(&mut self, ty: TyId, index: u32) -> bool {
        self.unset_tested(ty, index)
    }

    /// For generated code that walks or copies fields (glue: `any` reads, printing,
    /// reflection, cloning, comparing): where field `index` of a `ty` value, at `fp`, may hold
    /// nothing and its slot holds nothing, runs `unset` instead of what follows: it reads the
    /// field as JavaScript's `undefined` (boxes it, prints it, skips it), and either ends its
    /// block or falls through to where the code after the field goes on. Returns that block
    /// (the caller jumps to it when the field is done) when the field is tested, else `None`
    /// and nothing is emitted.
    pub(super) fn when_unset(
        &mut self,
        fp: &Place,
        ty: TyId,
        index: u32,
        unset: impl FnOnce(&mut Self),
    ) -> Option<crate::vir::BlockId> {
        if !self.unset_slot(ty, index) {
            return None;
        }
        let fty = self.cx.member_ty(ty, index);
        Some(self.when_slot_empty(fp, fty, unset))
    }

    /// Ends the field's set path at `after` (from `when_unset`) and goes on there.
    pub(super) fn unset_join(&mut self, after: Option<crate::vir::BlockId>) {
        if let Some(b) = after {
            if !self.dead() {
                self.goto(b);
            }
            self.switch_to(b);
        }
    }

    /// The first part (element or field, by index) of an inline tuple or object type `t` whose
    /// type is a slot type (`unset_slot_ty`): a set value has a nonzero word there. `None` for
    /// any other type, and for a boxed one (its box pointer is the slot).
    fn slot_part(&mut self, t: TyId) -> Option<(u32, TyId)> {
        if self.cx.boxed(t) {
            return None;
        }
        let parts: Vec<TyId> = match self.cx.kind(t) {
            TyKind::Tuple(es) => es,
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) if a.kind != hir::AdtKind::Class => {
                    let n = a.fields.len() as u32;
                    (0..n).map(|i| self.cx.member_ty(t, i)).collect()
                }
                _ => return None,
            },
            _ => return None,
        };
        (parts.into_iter().enumerate())
            .find(|&(_, e)| self.unset_slot_ty(e))
            .map(|(i, e)| (i as u32, e))
    }

    /// Whether the slot at `p`, of slot type `t` (`unset_slot_ty`), holds nothing: its first
    /// word is zero; for an inline tuple or object type, that of its first part of a slot type
    /// (`slot_part`), wherever its layout puts it.
    pub(super) fn slot_empty(&mut self, p: Place, t: TyId) -> Operand {
        // An unset array field holds the `undefined` box (undefined_array.rs, #4320).
        if self.cx.may_be_undefined_array(t) {
            return self.is_undefined_array(Operand::Copy(p));
        }
        let Some((v, member)) = self.unset_member(t) else {
            return self.first_word_empty(p, t);
        };
        // The union holds that member, and the member's slot is empty: tested first, as the
        // payload of another may be shorter.
        let view = self.cx.view(t, v);
        let tag = Operand::Copy(proj(&p, Proj::Field(0)));
        let is = Rvalue::Binary(BinOp::Eq, tag, cint(i128::from(v), Ty::U32));
        let is = self.rvalue_temp(Ty::Bool, is);
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(is.clone()));
        let (held, done) = (self.new_block(), self.new_block());
        self.branch(is, held, done);
        self.switch_to(held);
        let payload = proj(&proj(&p, Proj::Cast(view)), Proj::Field(1));
        let empty = self.first_word_empty(payload, member);
        self.assign(out.clone(), Rvalue::Use(empty));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// [`Self::slot_empty`] of a type that is no union, nor an array holding the `undefined` box.
    fn first_word_empty(&mut self, mut p: Place, mut t: TyId) -> Operand {
        while let Some((i, e)) = self.slot_part(t) {
            p = self.field_place(&p, t, i);
            t = e;
        }
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(p));
        let Operand::Copy(at) = at else {
            super::ice("a temporary is a copy")
        };
        let word = Operand::Copy(proj(&at, Proj::Deref(Ty::U64)));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, cint(0, Ty::U64)))
    }

    /// Is `e` a read of a field of a type of #4298 that a constructor may leave unset, whose
    /// value passes on untested (`unset_read_tested`)?
    pub(super) fn unset_soft_read(&mut self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Field { base, index, .. } = &e.kind else {
            return false;
        };
        if self.cx.hir.unset_fields().is_empty() {
            return false;
        }
        let bty = self.sub(base.ty);
        let fty = self.cx.member_ty(bty, *index);
        // An array that may be the `undefined` box is printed and converted as one wherever it
        // comes from (undefined_array.rs).
        self.unset_tested(bty, *index)
            && !self.unset_stops(fty)
            && !self.cx.may_be_undefined_array(fty)
    }

    /// Goes on where the slot at `p`, of type `t`, holds a value, after running `unset` where it
    /// holds nothing; `unset_join` ends the set path at the block returned.
    pub(super) fn when_slot_empty(
        &mut self,
        p: &Place,
        t: TyId,
        unset: impl FnOnce(&mut Self),
    ) -> crate::vir::BlockId {
        let empty = self.slot_empty(p.clone(), t);
        let (none, set, after) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(empty, none, set);
        self.switch_to(none);
        unset(self);
        if !self.dead() {
            self.goto(after);
        }
        self.switch_to(set);
        after
    }

    /// `e` as `any` / `unknown` `ty` (through `impl_index`), where `e` reads a field of a local
    /// of a type of #4298 that a constructor may leave unset: `undefined` where its slot holds
    /// nothing, as an unset field passes `undefined` on (`unset_read_tested`). The slot is
    /// tested before the value is taken, which counts it.
    pub(super) fn unset_soft_to_dyn(
        &mut self,
        e: &hir::Expr,
        cty: TyId,
        (ty, impl_index): (TyId, u32),
    ) -> Option<Operand> {
        // The read itself, also where it is shared into the `any` (`keep(x.f)`).
        let read = match &e.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => e,
        };
        let hir::ExprKind::Field { base, .. } = &read.kind else {
            return None;
        };
        // A path (a variable, a field of one), which reading again changes nothing; any other
        // base (a call's result) is evaluated once, and the value read from its place.
        let path = self.narrowed_path_name(base).is_some();
        if !self.cx.is_any_impl(impl_index)
            || !self.cx.is_dynamic(ty)
            || !self.unset_soft_read(read)
            || matches!(self.cx.kind(cty), TyKind::Promise(..)) && !self.cx.executor_loaded()
        {
            return None;
        }
        let p = self.place_expr(read);
        let vt = self.cx.ty(ty);
        let out_local = self.temp(vt);
        let out = Place::local(out_local);
        let after = self.when_slot_empty(&p, cty, |lw| {
            lw.any_nothing_into(hir::Nothing::Undefined, &out)
        });
        let v = match path {
            true => self.consume(e),
            false => self.share_value(Operand::Copy(p), cty),
        };
        let r = self.value_to_dyn(v, cty, ty, impl_index);
        // The value made here is the joined one's, which owns it (the `undefined` frees nothing).
        let owned = matches!(&r, Operand::Copy(rp) if self.take_temp(rp));
        self.assign(out.clone(), Rvalue::Use(r));
        self.unset_join(Some(after));
        if owned {
            self.own_temp(out_local, ty);
        }
        Some(Operand::Copy(out))
    }

    /// Stops with `msg` when the slot at `p`, of type `t`, holds nothing (`slot_empty`).
    pub(super) fn test_unset(&mut self, p: Place, t: TyId, msg: &str) {
        let unset = self.slot_empty(p, t);
        let (stop, go) = (self.new_block(), self.new_block());
        self.branch(unset, stop, go);
        self.switch_to(stop);
        let a = self.panic_text(msg);
        self.panic_call(a);
        self.switch_to(go);
    }

    /// Is the HIR `place` an `any` / `unknown` field that starts as the immortal `undefined`
    /// (`alloc_object_raw`, #4285)? A store to it drops the old value only when it isn't that.
    pub(super) fn starts_undefined(&mut self, place: &hir::Expr) -> bool {
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return false;
        };
        if self.cx.hir.unset_fields().is_empty() {
            return false;
        }
        let bt = self.sub(base.ty);
        let TyKind::Adt(d, _) = self.cx.kind(bt) else {
            return false;
        };
        let fty = self.cx.member_ty(bt, *index);
        self.cx.hir.unset_fields().contains(&(d, *index))
            && self.cx.is_dynamic(fty)
            && !self.cx.is_narrow_dynamic(fty)
    }

    /// Drops the `any` at `p` unless it holds the immortal `undefined` (`Cx::undefined_box`):
    /// a compare, no call.
    pub(super) fn drop_unless_undefined(&mut self, p: Place, ty: TyId) {
        let s = Operand::Const(crate::vir::Const::Static(self.cx.undefined_box()), Ty::Ptr);
        let data = Operand::Copy(proj(&p, Proj::Field(0)));
        let other = self.rvalue_temp(Ty::Bool, Rvalue::Binary(crate::vir::BinOp::Ne, data, s));
        let (drop, done) = (self.new_block(), self.new_block());
        self.branch(other, drop, done);
        self.switch_to(drop);
        self.drop_glue(p, ty);
        self.goto(done);
        self.switch_to(done);
    }
}

/// The method `p.then(f)`, `p.catch(g)` or `p.finally(h)` is, where `name` is std's function it
/// compiles to (`promiseThen`, `promiseThenAsync`, `promiseCatch`, ...: sema promise_then.rs), by
/// its qualified name: a user function of such a name is none.
/// `e` past a share of it (`Intrinsic::Share`).
pub(super) fn unshared(e: &hir::Expr) -> &hir::Expr {
    match &e.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } if args.len() == 1 => &args[0],
        _ => e,
    }
}

pub(super) fn promise_method(name: &str) -> Option<&'static str> {
    let item = name.strip_prefix(concat!(velt_common::std_dir!(prelude), "promise::"))?;
    ["then", "catch", "finally"].into_iter().find(|m| {
        item.strip_prefix("promise")
            .is_some_and(|r| r.to_lowercase().starts_with(m))
    })
}
