//! A call through an `any`: `o.m(args)`, `f(args)` and `o[k](args)`.
//!
//! JavaScript reads `o.m` before it evaluates the arguments. The `AnyCall` slot finds the member and
//! calls it in one step, after them: the same, unless an argument may replace the member, or a getter or a
//! proxy's trap gives it. There ([`Program::read_first`](velt_sema::hir::Program::read_first)) the
//! member is read first, as a value, and called with the object as its `this`. One that can't be read
//! as a value (a method of a string, an array or a class) can't be replaced either: the slot calls it.

use velt_sema::hir::{self, Callee, ExprKind as H, Nothing, ReadFirst, TyId, TyKind};

use crate::lower::any::TAG_UNDEFINED;
use crate::lower::any_awaited::Awaits;
use crate::lower::any_nullish::NullKey;
use crate::lower::module_state::walk_expr_writes;
use crate::lower::operand::proj;
use crate::lower::{cint, ice, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

fn awaits(awaited: bool) -> Awaits {
    match awaited {
        true => Awaits::Yes,
        false => Awaits::No,
    }
}

/// May evaluating the argument `e` do what a getter could tell?
fn may_run_code(e: &hir::Expr) -> bool {
    match &e.kind {
        H::ToDyn { expr, .. } => may_run_code(expr),
        H::Closure(_) => false,
        H::ArrayLit(parts) => parts.iter().any(may_run_code),
        H::AdtLit { fields, spread, .. } => spread.is_some() || fields.iter().any(may_run_code),
        _ => velt_sema::effects::may_change_memory(e),
    }
}

/// May other code go on while the argument `e` is evaluated: does it wait, or give a value of a generator?
fn waits(e: &hir::Expr) -> bool {
    let mut found = false;
    walk_expr_writes(e, &mut |x| {
        found |= match &x.kind {
            H::Await(_) => true,
            H::Call {
                callee: Callee::Intrinsic(i),
                ..
            } => {
                use hir::Intrinsic as I;
                matches!(i, I::Yield | I::YieldNow | I::YieldDelegate)
            }
            _ => false,
        }
    });
    found
}

impl FnLower<'_, '_> {
    /// The member `key` (at the address `ka`) of the `any` `data`, `desc`, read before the arguments
    /// `args` of its call where that may differ (module docs): `undefined` where it can't be read.
    fn read_first(
        &mut self,
        key: &hir::Expr,
        args: &[hir::Expr],
        (data, desc, ka): (&Operand, &Operand, &Operand),
    ) -> Option<Place> {
        let H::Lit(hir::Lit::Str(name)) = &key.kind else {
            return None;
        };
        let list = self.cx.hir.read_first();
        if self.dead() || list.is_empty() || !args.iter().any(may_run_code) {
            return None;
        }
        let when = (ReadFirst::ALL.into_iter()).find(|w| list.contains(&(name.clone(), *w)))?;
        let tells = match when {
            ReadFirst::Waits => args.iter().any(waits),
            ReadFirst::Runs => args.iter().any(|a| self.may_write_member(a, name)),
            ReadFirst::Given => true,
        };
        if !tells {
            return None;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let f = Place::local(self.temp(avt));
        self.any_nothing_into(Nothing::Undefined, &f);
        let fa = self.addr(f.clone());
        self.any_get_str_or(data, desc, ka.clone(), fa, false);
        self.own_place(f.clone(), any);
        Some(f)
    }

    /// The call of the member `f` that [`Self::read_first`] read, or, where it is `undefined`, the
    /// slot's ([`Self::any_call_status`]). Its status.
    fn call_read(
        &mut self,
        f: &Place,
        (key, ka, this): (Option<&hir::Expr>, Option<&Operand>, Option<Operand>),
        (data, desc): (Operand, Operand),
        (argv, argc, out): (Operand, Operand, vir::Local),
        awaited: bool,
    ) -> Operand {
        let tag = self.any_tag_of(Operand::Copy(proj(f, Proj::Field(1))));
        let none = cint(TAG_UNDEFINED as i128, Ty::U64);
        let none = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, none));
        let st = Place::local(self.temp(Ty::U8));
        let (slot, read, done) = (self.new_block(), self.new_block(), self.new_block());
        let some = self.new_block();
        self.branch(none, slot, some);
        self.switch_to(some);
        match self.cx.has_proxies() {
            true => {
                let any = self.cx.any_ty();
                let (fd, fdesc) = self.any_parts(Operand::Copy(f.clone()), any);
                let method = self.is_unbound(fd, fdesc);
                self.branch(method, slot, read);
            }
            false => self.goto(read),
        }
        for (at, by_slot) in [(slot, true), (read, false)] {
            self.switch_to(at);
            self.push_scope(ScopeKind::Block);
            let call = (argv.clone(), argc.clone(), out);
            let is = match by_slot {
                true => {
                    let of = (data.clone(), desc.clone());
                    self.any_call_status((key, ka, this.clone()), of, call, awaits(awaited))
                }
                false => {
                    let any = self.cx.any_ty();
                    let avt = self.cx.ty(any);
                    let Ty::Agg(a) = avt else {
                        ice("an `any` is an aggregate")
                    };
                    let o = Place::local(self.temp(avt));
                    let parts = vec![data.clone(), desc.clone()];
                    self.assign(o.clone(), Rvalue::Aggregate(a, parts));
                    let o = self.addr(o);
                    let f = self.any_parts(Operand::Copy(f.clone()), any);
                    self.any_call_status((None, None, Some(o)), f, call, awaits(awaited))
                }
            };
            self.assign(st.clone(), Rvalue::Use(is));
            self.pop_scope();
            self.goto(done);
        }
        self.switch_to(done);
        Operand::Copy(st)
    }

    /// `AnyCall` (`key` given) and `AnyApply`: the arguments boxed into a buffer the slot owns.
    pub(in crate::lower) fn any_call(
        &mut self,
        o: &hir::Expr,
        key: Option<&hir::Expr>,
        this: Option<&hir::Expr>,
        text: &hir::Expr,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        let ty = self.sub(ty);
        // Not a call in the receiver or an argument.
        let awaited = std::mem::take(&mut self.awaited_call);
        if let Some(k) = key {
            // The built-in methods the `AnyCall` slots look for (any_builtin.rs).
            match &k.kind {
                hir::ExprKind::Lit(hir::Lit::Str(name)) => self.cx.note_any_call_key(name),
                _ => self.cx.note_any_call_key(""),
            }
        }
        let (data, desc) = self.any_receiver(o);
        // `AnyApplyThis`: the address of the borrowed `this`, read before the arguments.
        let this = this.map(|t| {
            let tt = self.sub(t.ty);
            let tv = self.expr(t);
            let tp = self.place_of(tv, tt);
            self.addr(tp)
        });
        let ka = key.map(|k| {
            let kt = self.sub(k.ty);
            let kv = self.expr(k);
            let kp = self.place_of(kv, kt);
            self.addr(kp)
        });
        // A `null` / `undefined` receiver throws before the arguments are evaluated, as in
        // JavaScript (`n.f(g())` never calls `g`).
        if let (Some(ka), false) = (&ka, self.dead()) {
            self.any_nullish_check(&desc, NullKey::Str(ka));
        }
        // A spread call (`f(...xs)`, `o.m(a, ...xs)`): sema built the arguments as one `any[]`,
        // whose elements move into the call; its buffer is freed after it.
        let spread = match args {
            [a] => {
                let at = self.sub(a.ty);
                matches!(self.cx.kind(at), TyKind::Array(_)).then_some(at)
            }
            _ => None,
        };
        let first = match (key, &ka) {
            (Some(k), Some(ka)) => self.read_first(k, args, (&data, &desc, ka)),
            _ => None,
        };
        let vals = self.consume_each(args);
        if self.dead() {
            let vt = self.cx.ty(ty);
            return self.zero_value(vt);
        }
        let text = match &text.kind {
            hir::ExprKind::Lit(hir::Lit::Str(s)) => s.clone(),
            _ => "the value".to_string(),
        };
        let avt = self.cx.ty(ty);
        let (argv, argc) = match spread {
            Some(at) => {
                let v = vals
                    .into_iter()
                    .next()
                    .expect("ICE: spread call without its array");
                let vt = self.cx.ty(at);
                let held = Place::local(self.copy_to_temp(v, vt));
                let arr = self.content(&held, at);
                let argv = Operand::Copy(proj(&arr, Proj::Field(0)));
                let argc = Rvalue::Use(Operand::Copy(proj(&arr, Proj::Field(1))));
                let argc = self.rvalue_temp(Ty::U64, argc);
                // The call owns the elements: the array keeps none of them, and its buffer is
                // freed after the call, also when it throws.
                self.assign(proj(&arr, Proj::Field(1)), Rvalue::Use(cint(0, Ty::U64)));
                self.own_place(held, at);
                (argv, argc)
            }
            None if vals.is_empty() => (cint(0, Ty::Ptr), cint(0, Ty::U64)),
            None => {
                let tvt = self.cx.any_args_ty(vals.len());
                let buf = Place::local(self.temp(tvt));
                for (k, v) in vals.into_iter().enumerate() {
                    self.assign(proj(&buf, Proj::Field(k as u32)), Rvalue::Use(v));
                }
                (self.addr(buf), cint(args.len() as i128, Ty::U64))
            }
        };
        let out = self.temp(avt);
        let awaits = awaits(awaited);
        let call = (argv, argc, out);
        let how = (key, ka.as_ref(), this);
        let st = match first {
            Some(f) => self.call_read(&f, how, (data, desc), call, awaited),
            None => self.any_call_status(how, (data, desc), call, awaits),
        };
        self.class_call_check(&st, Place::local(out), ty);
        let what = "TypeError: calling '";
        let tail = "' through `any` is not supported for this value yet (#924)";
        let threw = Some((&Place::local(out), true));
        match &ka {
            Some(k) => self.any_status_check(st, (what, Some(k), tail), Some((&text, true)), threw),
            None => self.any_status_check(
                st,
                (
                    "TypeError: calling this function through `any` is not supported yet (#924)",
                    None,
                    "",
                ),
                Some((&text, true)),
                threw,
            ),
        }
        self.own_value(Operand::Copy(Place::local(out)), ty)
    }
}
