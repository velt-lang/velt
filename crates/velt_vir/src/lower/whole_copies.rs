//! The keys of a class instance that a literal spreads and its type hides (velt_sema
//! `body/expr/spread_class.rs`, #6860), read where the spread stands by a method sema made for the
//! class (`hir::Program::whole_copies`), into a new object with every own field of the instance. The
//! literal's object keeps that one ([`FnLower::whole_alone`]), or takes its keys from it
//! (extra_spread.rs). Nothing is read of an instance of a class no copy of which is shown.

use velt_sema::hir::spread_lit::{Plan, SpreadLit};
use velt_sema::hir::{self, ExprKind as H, TyId, TyKind};
use velt_sema::key_order::{PlanPart, PLAN_SOURCE};

use super::Part;
use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, record, Cx, FnLower, LInfo, LState, ScopeKind};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// May an instance of class `d`, or of one that extends it, be given keys?
    fn may_be_given_keys(&self, d: hir::DefId) -> bool {
        record::answer("keys_given_below", d, |o| {
            (self.hir.extra_keys().all(o).iter()).any(|&s| s == d || self.strict_subclass(s, d))
        })
    }
}

impl FnLower<'_, '_> {
    /// `let local = init` of an instance whose hidden keys the literal it is spread into may keep
    /// (`Intrinsic::WholeSource`): they are read here, and nothing is stored. `false` for another
    /// `init`.
    pub(in crate::lower) fn let_whole_source(
        &mut self,
        local: hir::LocalId,
        init: &hir::Expr,
    ) -> bool {
        let H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::WholeSource),
            args,
        } = &init.kind
        else {
            return false;
        };
        let [source, into, taken @ ..] = args.as_slice() else {
            crate::lower::ice("`WholeSource` without its literal's type")
        };
        let into = self.sub(into.ty);
        if self.cx.extras_slot(into).is_none() {
            return true;
        }
        let t = self.sub(source.ty);
        self.note_whole_now(local, source, t);
        let names = taken.iter().filter_map(|k| match &k.kind {
            H::Lit(hir::Lit::Str(k)) => Some(k.to_string()),
            _ => None,
        });
        self.rest_took.insert(local, names.collect());
        true
    }

    /// The keys that the objects at `srcs`, which generic code spreads into a new one of type `ty` with
    /// the fields `names` (`Intrinsic::SpreadObject`), have and their types hide or lack: what a
    /// spread literal of them says (velt_sema `Ctx::note_generic_spread`). `None` where the program
    /// has no such key.
    pub(in crate::lower) fn generic_kept(
        &mut self,
        srcs: &[(Place, TyId)],
        names: &[String],
        ty: TyId,
    ) -> Option<SpreadLit> {
        self.cx.extras_slot(ty)?;
        let (mut sources, mut kept) = (vec![], vec![]);
        for (at, t) in srcs {
            let TyKind::Adt(d, _) = self.cx.kind(*t) else {
                continue;
            };
            let fields: Vec<(String, bool)> = (self.cx.adt_def(d).fields.iter())
                .map(|f| (f.name.clone(), f.private))
                .collect();
            let pairs: Vec<[u32; 2]> = (fields.iter().enumerate())
                .filter_map(|(j, f)| Some([names.iter().position(|n| *n == f.0)? as u32, j as u32]))
                .collect();
            let whole = self.cx.hir.whole_copies().get(&d).is_some();
            // An instance without such keys has those of its fields alone.
            if !whole && self.cx.is_class(*t) && self.cx.extras_slot(*t).is_none() {
                kept.extend(pairs.iter().map(|p| p[0]));
                continue;
            }
            // Read where the spread stands, by a variable of its own.
            let vt = self.cx.ty(*t);
            let now = self.copy_to_temp(Operand::Copy(at.clone()), vt);
            let local = hir::LocalId(self.info.len() as u32);
            self.info
                .push(LInfo::new(Some(now), *t, false, false, LState::Init));
            let source = sources.len() as u32;
            sources.push(local);
            if !whole {
                kept.extend([PLAN_SOURCE, d.0, source, 0, pairs.len() as u32]);
                kept.extend(pairs.into_flattened());
            } else {
                // Its fields are the parts after it, as in a plain spread: it may have no others.
                kept.extend([PLAN_SOURCE, d.0, source, 0, 0]);
                kept.extend(pairs.iter().map(|p| p[0]));
                let (kind, span) = (H::Local(local, hir::UseMode::Borrow), Default::default());
                self.note_whole_now(local, &hir::Expr { kind, ty: *t, span }, *t);
                // Those a `...rest` leaves out.
                let gone = (fields.into_iter()).filter(|f| !f.1 && !names.contains(&f.0));
                self.rest_took.insert(local, gone.map(|f| f.0).collect());
            }
        }
        Some(SpreadLit {
            sources,
            finished_later: false,
            copied: None,
            kept: Plan(kept),
            quiet: true,
        })
    }

    /// The hidden keys of the instance `source` of class type `t`, kept for the plan's source
    /// `local`: null where it has none.
    fn note_whole_now(&mut self, local: hir::LocalId, source: &hir::Expr, t: TyId) {
        let TyKind::Adt(d, targs) = self.cx.kind(t) else {
            return;
        };
        let Some(&(method, private, _)) = self.cx.hir.whole_copies().get(&d) else {
            return;
        };
        let Some(extras) = self.cx.extras_ty() else {
            return;
        };
        let keys = Place::local(self.temp(Ty::Ptr));
        self.assign(keys.clone(), Rvalue::Use(cint(0, Ty::Ptr)));
        let done = self.new_block();
        // A typed proxy's keys are its traps' (velt_sema `spread_proxy.rs`).
        if self.cx.proxiable(t) {
            let at = self.place_expr(source);
            if self.dead() {
                return;
            }
            if let Some(tagged) = self.stands_for(&at, t) {
                let plain = self.new_block();
                self.branch(tagged, done, plain);
                self.switch_to(plain);
            }
        }
        if !private {
            // Only an instance of a subclass has some.
            let (exact, read) = (self.exact_class_test(source), self.new_block());
            if self.dead() {
                return;
            }
            self.branch(exact, done, read);
            self.switch_to(read);
        }
        let ret = self.cx.fn_def(method).ret;
        let call = hir::Expr {
            kind: H::Call {
                callee: hir::Callee::Def(method, targs),
                args: vec![source.clone()],
            },
            ty: ret,
            span: source.span,
        };
        self.push_scope(ScopeKind::Block);
        let made = self.consume(&call);
        self.pop_scope();
        if !self.dead() {
            let any = self.cx.any_ty();
            let vt = self.cx.ty(any);
            let made = Place::local(self.copy_to_temp(made, vt));
            self.whole_kept(&made, &keys, done);
        }
        if !self.dead() {
            self.goto(done);
        }
        self.switch_to(done);
        // Until the literal has taken them (extra_spread.rs `spread_made`).
        self.own_place(keys.clone(), extras);
        self.kept_now.insert(local, keys);
    }

    /// The hidden field for the new object in the `any` at `made`, taken here, into `keys`: that object
    /// itself where its type has a tag (extra_tags.rs), then on to `done`, else, going on here, an
    /// `ExtraKeys` of it.
    fn whole_kept(&mut self, made: &Place, keys: &Place, done: BlockId) {
        let table = Operand::Copy(proj(made, Proj::Field(1)));
        for (tag, t) in self.cx.extra_tags() {
            let want = self.extra_table(t);
            let is = Rvalue::Binary(BinOp::Eq, table.clone(), want);
            let is = self.rvalue_temp(Ty::Bool, is);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let data = Operand::Copy(proj(made, Proj::Field(0)));
            let e = self.extras_tagged(data, cint(tag, Ty::U64));
            self.assign(keys.clone(), Rvalue::Use(e));
            self.goto(done);
            self.switch_to(no);
        }
        let src = ty::Any::moved(self.addr(made.clone()));
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_from(self, Construct::ExtraKeys, src)
            .emit(self)
            .op();
        self.pop_scope();
        self.assign(keys.clone(), Rvalue::Use(e));
    }

    /// Are the keys kept for the plan's source `local` of `sources` those a class instance's type hides
    /// ([`Self::let_whole_source`])? An instance may have others, which a view added.
    pub(in crate::lower) fn whole_source(&self, sources: &[hir::LocalId], local: u32) -> bool {
        (sources.get(local as usize)).is_some_and(|l| self.rest_took.contains_key(l))
    }

    /// The keys an object rest took from the plan's source `local` of `sources`.
    fn rest_took(&self, sources: &[hir::LocalId], local: u32) -> Vec<String> {
        let taken = sources.get(local as usize);
        let taken = taken.and_then(|l| self.rest_took.get(l));
        taken.cloned().unwrap_or_default()
    }

    /// The `ExtraKeys` of the new object of type `ty` made of `parts`, where one class instance gives
    /// all its hidden keys and none is the value of a field: those read of the instance, with the
    /// fields before them.
    pub(in crate::lower) fn whole_alone(
        &mut self,
        s: &SpreadLit,
        parts: &[Part],
        ty: TyId,
    ) -> Option<Place> {
        let mut found: Option<(u32, TyId)> = None;
        // The fields given a value before it and after it.
        let (mut before, mut after): (Vec<u32>, Vec<u32>) = (vec![], vec![]);
        for (p, source) in parts {
            match (p, source) {
                (PlanPart::Key(i), _) if found.is_none() => before.push(*i),
                (PlanPart::Key(i), _) => after.push(*i),
                (PlanPart::Source { local, .. }, Some((_, t)))
                    if self.whole_source(&s.sources, *local) =>
                {
                    if found.replace((*local, *t)).is_some() {
                        return None;
                    }
                }
                (PlanPart::Source { pairs, .. }, Some((_, t))) => {
                    if self.cx.extras_slot(*t).is_some() {
                        return None;
                    }
                    if found.is_none() {
                        before.extend(pairs.iter().map(|p| p[0]));
                    }
                }
                _ => return None,
            }
        }
        let (local, t) = found?;
        let (TyKind::Adt(class, _), TyKind::Adt(d, _)) = (self.cx.kind(t), self.cx.kind(ty)) else {
            return None;
        };
        let (_, _, hidden) = self.cx.hir.whole_copies().get(&class)?;
        let fields = &self.cx.adt_def(d).fields;
        // One that may be given keys has any other name among them.
        let given = self.cx.may_be_given_keys(class);
        let own = |n: &String| (self.cx.adt_def(class).fields.iter()).any(|f| f.name == *n);
        let of_hidden = |i: u32| {
            let name = &fields[i as usize].name;
            !after.contains(&i) && (hidden.contains(name) || given && !own(name))
        };
        if (0..fields.len() as u32).any(of_hidden) {
            return None;
        }
        let before: Vec<String> = (before.iter())
            .filter_map(|&i| fields.get(i as usize).map(|f| f.name.clone()))
            .collect();
        let keys = self.kept_now(&s.sources, local)?;
        self.take_temp(&keys);
        let gone = self.rest_took(&s.sources, local);
        if !before.is_empty() || !gone.is_empty() {
            let str_ = self.cx.str_ty();
            let sa = self.cx.intern(TyKind::Array(str_));
            self.extras_boxed(&keys);
            // The lists are the new keys': no drop here.
            self.push_scope(ScopeKind::Block);
            let [before, gone] = [before, gone].map(|names| {
                let list = self.str_list(&names);
                ty::Array::<ty::Str>::moved(self.array_arg(&list, sa))
            });
            let e = ty::ExtraKeys::arg(Operand::Copy(keys.clone()));
            hooks::extra_after(self, Construct::ExtraKeys, e, before, gone).emit(self);
            self.scopes.pop();
        }
        Some(keys)
    }

    /// The instance whose keys are at `keys` ([`Self::note_whole_now`], the plan's source `local` of
    /// `sources`) is spread next into the object of type `into` that has `e`.
    pub(in crate::lower) fn whole_taken(
        &mut self,
        e: &Place,
        keys: &Place,
        (sources, local): (&[hir::LocalId], u32),
        into: TyId,
    ) {
        let (some, done) = (self.non_null(Operand::Copy(keys.clone())), self.new_block());
        self.when(some, done);
        self.extras_boxed(keys);
        let gone = self.rest_took(sources, local);
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let gone = self.str_list(&gone);
        let fields = self.own_names(into);
        let [g, f] = [&gone, &fields].map(|p| self.array_arg(p, sa));
        self.push_scope(ScopeKind::Block);
        hooks::extra_whole(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(Operand::Copy(e.clone())),
            ty::Array::<ty::Str>::arg(g),
            ty::Array::<ty::Str>::arg(f),
            ty::ExtraKeys::arg(Operand::Copy(keys.clone())),
        )
        .emit(self);
        self.pop_scope();
        for p in [gone, fields] {
            self.drop_glue(p, sa);
        }
        if self.take_temp(keys) {
            if let Some(t) = self.cx.extras_ty() {
                self.drop_glue(keys.clone(), t);
            }
        }
        self.goto(done);
        self.switch_to(done);
    }
}
