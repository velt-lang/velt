//! Narrowing of nullable fields (`if (node.left === null) return 1; … node.left`), as TS does
//! for property accesses. A field path of a local (`node.left`, `this.a.b`) that a condition
//! proves non-null gets a *token*: a hidden unit local of the frame whose `NonNull` fact lives in
//! the scopes like a local's, so branches, joins and loops treat it like any other narrowing.
//!
//! A narrowed read is an in-place unwrap that lowering checks (`UnwrapSome` of a field, unlike
//! of a narrowed local, tests the tag): a call between the check and the read may change the
//! field (TS ignores that), and then the read panics instead of reading `null` as an object. Assigning the path (or a prefix of it, or
//! its root local) drops the narrowing.
//!
//! `instanceof` narrows a field path to a subclass only when every field on it is `readonly`
//! (`node.left instanceof Num`): the read is not checked again, so the object must not change
//! between the test and the read. A union field is narrowed to its members that may be instances
//! of the class either way (`x.t: C | { c: number }`): which member it holds is checked again.

use velt_common::Span;
use velt_syntax::ast;

use super::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, LocalId, TyId};

/// A narrowed field path: the root local, the field names, and the token local.
#[derive(Clone)]
pub(crate) struct FieldToken {
    pub(super) root: LocalId,
    pub(super) path: Vec<String>,
    pub(super) token: LocalId,
    /// The union whose members its `Members` facts count, once a test made one. A property that
    /// members of a union have with other types (`r.v`) is of another union in each branch that
    /// narrows `r`: such a test gets a token of its own (`members_token`).
    pub(super) of: Option<TyId>,
    /// The path's type as the last such test found it, with its nothings.
    pub(super) ty: Option<TyId>,
}

/// Is there an assertion on path `e` (`x!`, `x[0]!.a`)?
pub(super) fn asserts(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::NonNull(_) => true,
        ast::ExprKind::Paren(x)
        | ast::ExprKind::Member { object: x, .. }
        | ast::ExprKind::Index { object: x, .. } => asserts(x),
        _ => false,
    }
}

/// What holds where a test is true, and where it is false.
type TestFacts = (Vec<super::narrow::Fact>, Vec<super::narrow::Fact>);

impl FnCx<'_, '_> {
    /// The token of field path `e` (`x.a.b` on a local `x`), created when missing.
    pub(crate) fn field_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        // A nullable module variable (`global_narrow`), for an assignment to it.
        let Some((root, path)) = self.field_path(e, true) else {
            return self.nullable_global(e);
        };
        let token = match self.find_token(root, &path) {
            Some(t) => t,
            None => {
                let unit = self.cx.ty.unit;
                let token =
                    self.new_local("<narrowed field>", unit, false, e.span, LocalKind::Temp);
                self.f.field_tokens.push(FieldToken {
                    root,
                    path,
                    token,
                    of: None,
                    ty: None,
                });
                token
            }
        };
        if asserts(e) {
            self.f.asserted_paths.insert(token);
        }
        Some(token)
    }

    /// `object.prop`, a member of an intersection's part (`crate::part_access`), was assigned:
    /// what was known of it no longer holds, and it is not null when `present` is, or holds
    /// what the checked value `stored` (of the member's type) is.
    pub(crate) fn part_member_assigned(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        present: bool,
        stored: Option<&hir::Expr>,
    ) {
        let Some((root, path)) = self.member_path(object, prop, true) else {
            return;
        };
        let below: Vec<LocalId> = (self.f.field_tokens.iter())
            .filter(|t| t.root == root && t.path.starts_with(&path))
            .map(|t| t.token)
            .collect();
        for t in below {
            self.unnarrow(t);
        }
        if !present && stored.is_none() {
            return;
        }
        let token = match self.find_token(root, &path) {
            Some(t) => t,
            None => {
                let unit = self.cx.ty.unit;
                let token =
                    self.new_local("<narrowed field>", unit, false, prop.span, LocalKind::Temp);
                self.f.field_tokens.push(FieldToken {
                    root,
                    path,
                    token,
                    of: None,
                    ty: None,
                });
                token
            }
        };
        match stored {
            Some(v) if !present => self.narrow_to_assigned(token, v.ty, v),
            _ => self.narrow(&super::narrow::Fact::NonNull(token)),
        }
    }

    /// `h`, the value of `object.prop`, as its payload if a condition proved it non-null, and
    /// as the union member a `typeof` test narrowed it to. A read narrowed to several members
    /// (or to members but not past its `null`) where `exp` is not its declared type reads as
    /// the union of those members (`string | undefined` of `string | (() => string) |
    /// undefined` after `typeof x.f === "function"` returned).
    pub(crate) fn narrowed_field(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        h: hir::Expr,
        want: Want,
        exp: Option<TyId>,
    ) -> hir::Expr {
        if self.f.field_tokens.is_empty() {
            return h;
        }
        if self.cx.dynamic(h.ty).is_some() {
            return self.narrowed_dynamic_field(object, prop, h, want);
        }
        let payload = self.present_payload(h.ty);
        let union = self.cx.union_members(payload.unwrap_or(h.ty));
        if payload.is_none() && union.is_none() && h.ty != self.cx.ty.str_ {
            return h;
        }
        let Some((root, path)) = self.member_path(object, prop, false) else {
            return h;
        };
        let core = payload.unwrap_or(h.ty);
        let Some(t) = self.token_of(root, &path, core) else {
            return h;
        };
        // A test the path's `weak` field kept from narrowing it: an error at this read gets the
        // note (`refuse_fact`).
        self.note_refused_read(t, h.span);
        if h.ty == self.cx.ty.str_ {
            return self.string_read(t, h, exp, want);
        }
        // A field path of a local (not of a module variable, without a `r[k]` key).
        // One a cast was assigned to reads like those (`cast_narrowed`).
        let local_path = self.token_global_ty(root).is_none()
            && !path.iter().any(|p| p.starts_with('\0'))
            && !self.cast_narrowed(t);
        let allowed = self.allowed_of(t, core);
        let member = match (&union, allowed.as_deref()) {
            (Some(ms), Some(&[v])) => Some((v, ms[v as usize])),
            _ => None,
        };
        // The members a test left, when they are some but not all of them and the read is a
        // value whose expected type is not the field's own.
        let test = self.field_test == Some(h.span);
        let some = match (&union, allowed) {
            (Some(ms), Some(vs)) if vs.len() < ms.len() && want != Want::BorrowMut && !test => {
                Some((ms.clone(), vs))
            }
            _ => None,
        };
        let base_mode = match want {
            Want::BorrowMut => hir::UseMode::BorrowMut,
            _ => hir::UseMode::Borrow,
        };
        let span = h.span;
        // A read that does not need the payload (`console.log(o.f)`, a test operand) reads the
        // field as it is: a call may have cleared it (`checked_copies`).
        // Where no type is expected, a path that a `switch` narrowed is the member only if the
        // program needs that (`asked_guards`): `const s = o.shape; s.r`, `{ ...o.shape }`. Nor is
        // one while a type parameter is open (`id(o.shape)`): the argument tells it.
        let soft = !local_path && self.f.asserted_paths.contains(&t);
        let open = |e: TyId| self.cx.ty.core(e).unwrap_or(e) == self.cx.ty.error;
        let exp = exp.filter(|&e| !soft || !open(e));
        let asked = exp.is_none()
            && soft
            && self.raw_read != Some(span)
            && !self.as_is_spans.contains(&span)
            && !test
            && self.cx.note_guard_call(span, None);
        let raw = self.raw_read == Some(span)
            || (self.is_narrowed(t)
                && !asked
                && !self.needs_payload(span, exp, want, local_path, h.ty));
        if payload.is_some() && raw {
            return h;
        }
        // The same for a path narrowed to several members by a `switch` (or tested through `x!`):
        // what is there may be another by now, which is the value where any will do.
        if some.is_some()
            && member.is_none()
            && soft
            && !asked
            && !self.needs_payload(span, exp, want, local_path, h.ty)
        {
            return h;
        }
        // A `typeof` narrowing to one member is not needed where the field fits as it is.
        if payload.is_none()
            && member.is_some()
            && !asked
            && !self.needs_payload(span, exp, want, local_path, h.ty)
        {
            return h;
        }
        let h = match payload {
            Some(payload) if self.is_narrowed(t) => {
                let mode = match member {
                    Some(_) => base_mode,
                    None => self.use_mode(payload, want),
                };
                // Each `UnwrapSome` of a field place checks it again (`checked_unwrap`).
                self.unwrap_present(h, mode, span)
            }
            // `x.f !== undefined` on a `T | null | undefined` field: its `T | null`.
            Some(_) if self.is_three_state(h.ty) && self.excludes(t, hir::Nothing::Undefined) => {
                let mid = self
                    .cx
                    .ty
                    .opt_payload(h.ty)
                    .expect("ICE: option without a payload");
                return self.checked_unwrap(h, mid, want, span);
            }
            Some(_) => {
                return match some {
                    Some((ms, vs)) if exp != Some(h.ty) => {
                        self.narrowed_option_read(h, &ms, vs, span)
                    }
                    _ => h,
                };
            }
            None => h,
        };
        let h = match self.open_held_view(t, h) {
            Ok(v) => return v,
            Err(h) => h,
        };
        if let (None, Some((ms, vs))) = (member, some) {
            if exp != Some(h.ty) {
                return self.narrowed_union_read(h, &ms, vs, span);
            }
            return h;
        }
        match member {
            // `typeof x.f === "string"` (#1264): lowering checks the variant again, as a call
            // since the test may have changed the field.
            Some((variant, m)) => {
                let mode = self.use_mode(m, want);
                let kind = H::UnwrapVariant {
                    expr: Box::new(h),
                    variant,
                    mode,
                };
                let h = self.mk(kind, m, span);
                self.string_read(t, h, exp, want)
            }
            None => self.string_read(t, h, exp, want),
        }
    }

    /// The operand `e` of a type test (`typeof e`, `e instanceof C`, `e === lit`), checked: a
    /// narrowed field reads as it is (`FnCx::field_test`).
    pub(crate) fn type_test_operand(&mut self, e: &ast::Expr) -> hir::Expr {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let outer = self.field_test.replace(inner.span);
        let tested = self.tested_nullish.replace(inner.span);
        let test =
            super::expr::is_cast_member(inner).then_some((inner.span, super::expr::CastTest::AsIs));
        let cast = std::mem::replace(&mut self.cast_member_test, test);
        let h = self.chain_operand(e, |s| s.expr(e, None, Want::Borrow));
        self.tested_nullish = tested;
        (self.field_test, self.cast_member_test) = (outer, cast);
        if test.is_some() && super::places::is_place(&h) {
            // A field read of a checked assertion (`(u as M).f` that reads no member's own
            // property): not a place whose type answers the test, so the check runs.
            let (ty, span) = (h.ty, h.span);
            let block = crate::hir::Block {
                stmts: vec![],
                value: Some(Box::new(h)),
                span,
            };
            return self.mk(crate::hir::ExprKind::Block(block), ty, span);
        }
        self.empty_element(h)
    }

    /// `h`, the value of `object.prop`, as the subclass an `instanceof` test narrowed it to.
    pub(crate) fn downcast_field(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        h: hir::Expr,
    ) -> hir::Expr {
        let found = self.member_path(object, prop, false);
        let module = found
            .as_ref()
            .is_some_and(|(root, _)| self.token_global_ty(*root).is_some());
        let token = found.and_then(|(root, path)| self.find_token(root, &path));
        match token {
            Some(t) if self.f.mutable_tests.contains(&t) => {
                self.f.unnarrowed_reads.push((h.span, module));
                h
            }
            Some(t) => {
                self.note_refused_read(t, h.span);
                self.downcast_narrowed(t, h)
            }
            None => h,
        }
    }

    /// `e instanceof C` on a field path that cannot be narrowed (not all `readonly`): later reads
    /// of it get a note when they fail (`unnarrowed_note`).
    pub(crate) fn note_mutable_test(&mut self, e: &ast::Expr) {
        if let Some(token) = self.field_token(e) {
            self.f.mutable_tests.push(token);
        }
    }

    /// A note for a failed member access on `recv` (at `span`) if `recv` is a field that an
    /// `instanceof` test could not narrow.
    pub(crate) fn unnarrowed_note(&self, span: Span) -> Option<&'static str> {
        let (_, module) = self.f.unnarrowed_reads.iter().find(|(s, _)| *s == span)?;
        Some(match module {
            true => "`instanceof` does not narrow a field of a module variable: a call between the test and this read may assign the variable; copy the field into a local and test the local",
            false => "`instanceof` does not narrow this field: it is not `readonly`, so it could change between the test and this read; copy it into a local and test the local",
        })
    }

    /// `h`, the value of `object.prop` of type `any` or `unknown`, as the type a test narrowed
    /// the path to (`typeof x.f === "string"`, a type predicate), converted from the value
    /// held, as a narrowed variable is (`downcast_narrowed`).
    fn narrowed_dynamic_field(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        h: hir::Expr,
        want: Want,
    ) -> hir::Expr {
        let raw = Some(h.span);
        if want == Want::BorrowMut || self.raw_read == raw || self.dynamic_raw == raw {
            return h;
        }
        let Some((root, path)) = self.member_path(object, prop, false) else {
            return h;
        };
        match self.find_token(root, &path) {
            Some(t) => match self.narrowed_class(t) {
                // Another object may be there by now (a call since, a getter): checked again.
                Some(c) if self.cx.class_of(c).is_some() => {
                    let (span, value) = (h.span, self.share_if_place(h));
                    self.intrinsic(hir::Intrinsic::AnyTo, vec![value], c, span)
                }
                Some(_) => self.downcast_narrowed(t, h),
                None => h,
            },
            None => h,
        }
    }

    /// The token and the type (as narrowed so far) of `e` when it is a path of `readonly` class
    /// fields of a local (`node.left.right`), and not of a union type.
    pub(crate) fn readonly_field_path(&mut self, e: &ast::Expr) -> Option<(LocalId, TyId)> {
        let (root, path) = self.field_path(e, true)?;
        // A module variable may be reassigned by any call before the read, which is not
        // checked again (`global_narrow`).
        if self.token_global_ty(root).is_some() {
            return None;
        }
        let mut t = self.narrowed_local_ty(root);
        for k in 0..path.len() {
            let (d, _) = self.cx.class_of(t)?;
            // The field this code names (`#x` lexically: a subclass's own `#x` is another
            // field than the base's), then whether that one is `readonly`.
            let owner = self.name_owner(&path[k]);
            let (i, fty) = self.cx.field_seen_from(t, &path[k], owner)?;
            let a = self.cx.adt(d)?;
            if !a.fields.get(i as usize).is_some_and(|f| f.readonly) {
                return None;
            }
            t = fty;
            let narrowed = self.find_token(root, &path[..=k]);
            if let Some(c) = narrowed.and_then(|tk| self.narrowed_class(tk)) {
                if self.downcast_applies(t, c) {
                    t = c;
                }
            }
        }
        let u = self.cx.ty.core(t).unwrap_or(t);
        if self.cx.union_def(u).is_some() {
            return None;
        }
        Some((self.field_token(e)?, t))
    }

    /// `e instanceof C` on a field path that is not all `readonly` (or not of classes), whose
    /// type is a nullable `C` (`o.next instanceof A` with `next?: A | null`): when true, the
    /// field is not null. Reads of it are checked again where they happen, as after `!= null`.
    pub(crate) fn nullable_instance_field(
        &mut self,
        e: &ast::Expr,
        class: hir::DefId,
    ) -> Option<LocalId> {
        let (root, path) = self.field_path(e, true)?;
        let mut t = self.narrowed_local_ty(root);
        for name in &path {
            let t0 = self.cx.ty.core(t).unwrap_or(t);
            t = self.path_step_ty(t0, name, None)?;
        }
        let p = self.cx.ty.core(t)?;
        let yes = matches!(
            self.instance_kind(p, class),
            Ok(super::expr::downcast::Instance::Yes)
        );
        yes.then(|| self.field_token(e)).flatten()
    }

    /// The facts of `e instanceof C` on a field path of a union type that is not all `readonly`:
    /// the members it may be, checked again where the field is read, and whether they say all the
    /// test does (not for a subclass of a member, as which the field is not read).
    pub(super) fn union_instance_field(
        &mut self,
        e: &ast::Expr,
        class: hir::DefId,
    ) -> Option<(TestFacts, bool)> {
        use super::expr::downcast::Instance;
        use super::narrow::Fact;
        let (token, nullable, u, _) = self.field_with_members(e)?;
        let members = self.cx.union_members(u)?;
        let kinds: Vec<Instance> = (members.iter())
            .map(|m| self.instance_kind(*m, class).unwrap_or(Instance::No))
            .collect();
        let those = |not: Instance| {
            let at = (0..kinds.len() as u32).filter(|&i| kinds[i as usize] != not);
            Fact::Members(token, at.collect())
        };
        let mut t = vec![those(Instance::No)];
        let f = vec![those(Instance::Yes)];
        if nullable && kinds.iter().any(|k| *k != Instance::No) {
            t.push(Fact::NonNull(token));
        }
        let whole = !kinds.iter().any(|k| matches!(k, Instance::Maybe(_)));
        Some(((t, f), whole))
    }

    /// The type local `l` reads as here (null, union member and subclass narrowing applied).
    pub(crate) fn narrowed_local_ty(&mut self, l: LocalId) -> TyId {
        let t = match self.token_global_ty(l) {
            Some(t) => t,
            None => self.local_ty(l),
        };
        self.narrowed_as(l, t)
    }

    /// `t`, the type of local or field token `l`, as narrowed here.
    fn narrowed_as(&mut self, l: LocalId, mut t: TyId) -> TyId {
        if let Some(p) = self.cx.ty.core(t) {
            if !self.is_narrowed(l) {
                return t;
            }
            t = p;
        }
        if let Some(view) = self.open_instance_ty(l, t) {
            return view;
        }
        if let Some(members) = self.cx.union_members(t) {
            match self.allowed_of(l, t).as_deref() {
                Some([v]) => t = members[*v as usize],
                _ => return t,
            }
        }
        match self.narrowed_class(l) {
            Some(c) if self.downcast_applies(t, c) => c,
            Some(c) if self.cx.enum_base(c) == Some(t) && self.reads_enum(l, c) => c,
            _ => t,
        }
    }

    /// The type of field `name` of a `t`, a step of a field path: also a member of an
    /// intersection's part (`crate::part_access`), a named one of a record's view
    /// (`crate::index_signatures`), or the element at an index (`p[0]`) of a tuple or an array.
    fn path_step_ty(&mut self, t: TyId, name: &str, owner: Option<hir::DefId>) -> Option<TyId> {
        // An element with a `const` as its index (`key_narrow`).
        if let (true, hir::TyKind::Array(e)) = (name.starts_with('\0'), self.cx.ty.kind(t)) {
            return Some(*e);
        }
        if let Ok(n) = name.parse::<usize>() {
            match self.cx.ty.kind(t) {
                hir::TyKind::Tuple(ts) => return ts.get(n).copied(),
                hir::TyKind::Array(elem) => return Some(*elem),
                _ => {}
            }
        }
        match self.cx.field_seen_from(t, name, owner) {
            Some((_, t)) => Some(t),
            None => (self.iface_field_of(t, name))
                .filter(|f| f.part)
                .map(|f| f.ty)
                .or_else(|| self.cx.record_view_member(t, name))
                // `r["a"]` of a record.
                .or_else(|| {
                    let (_, v) = self.record_args(t)?;
                    Some(match self.cx.ty.nothing_of(v) {
                        None => self.cx.ty.option_of(v, hir::Nothing::Undefined),
                        Some(_) => v,
                    })
                })
                .or_else(|| self.getter_ty(t, name)),
        }
    }

    /// The type of getter `name` of a `t`: TypeScript narrows a property whose accessor a test
    /// read as it narrows a field, though each read calls the getter again.
    fn getter_ty(&mut self, t: TyId, name: &str) -> Option<TyId> {
        let (d, args) = self.cx.class_of(t)?;
        let found = crate::collect::lookup_method(self.cx, d, &args, name)?;
        let info = self.cx.fn_info(found.def());
        let ret = (info.is_getter && !found.is_static()).then_some(info.ret)?;
        Some(self.cx.subst(ret, &found.owner_args()))
    }

    /// `typeof x.f === tag` on field path `e` of a local (#1264), or on a module variable of a
    /// union type or `string` (`global_narrow`): its token, whether its type is
    /// nullable, the type without the nothings, and the nothings.
    pub(super) fn field_with_members(
        &mut self,
        e: &ast::Expr,
    ) -> Option<(LocalId, bool, TyId, Option<hir::Nothing>)> {
        let found = self.any_path_with_members(e)?;
        if found.1 {
            self.f.nullable_paths.insert(found.0);
        }
        Some(found)
    }

    fn any_path_with_members(
        &mut self,
        e: &ast::Expr,
    ) -> Option<(LocalId, bool, TyId, Option<hir::Nothing>)> {
        if let Some(found) = self.global_with_members(e) {
            return Some(found);
        }
        let (root, path) = self.field_path(e, true)?;
        let mut t = self.narrowed_local_ty(root);
        for k in 0..path.len() {
            if k > 0 {
                let core = self.cx.ty.core(t).unwrap_or(t);
                if let Some(token) = self.token_of(root, &path[..k], core) {
                    t = self.narrowed_as(token, t);
                }
            }
            let owner = self.name_owner(&path[k]);
            // Through a nullable step (`typeof c?.headers`, tested as `c.headers` where `c` is
            // known to hold a value: `typeof_split`).
            let step = self.cx.ty.core(t).unwrap_or(t);
            t = match self.path_step_ty(step, &path[k], owner) {
                Some(t) => t,
                // A property each member of the union has (`r.value` of `{ value: number } | {
                // value: N }`): of what the read gives.
                None if k + 1 == path.len() && self.cx.union_def(step).is_some() => {
                    self.trial_with(|s| s.unnarrowed(e).ty)?
                }
                None => return None,
            };
        }
        let core = self.cx.ty.core(t).unwrap_or(t);
        let token = self.field_token(e)?;
        let token = self.members_token(token, core, t);
        let nothing = self.cx.ty.nothing_of(t);
        Some(match self.cx.ty.core(t) {
            Some(p) => (token, true, p, nothing),
            None => (token, false, t, nothing),
        })
    }

    /// The union that field path `e` is declared as, when a test narrowed it to some of the
    /// members, and whether it may be a nothing too.
    pub(super) fn narrowed_union_path(&mut self, e: &ast::Expr) -> Option<(TyId, bool)> {
        let path = matches!(
            e.kind,
            ast::ExprKind::Member { .. } | ast::ExprKind::Index { .. }
        );
        let (root, path) = path.then(|| self.field_path(e, false))??;
        let token = self.find_token(root, &path)?;
        self.allowed_members(token)?;
        let (token, nullable, u, _) = self.field_with_members(e)?;
        let left = self.allowed_of(token, u)?;
        let all = self.cx.union_members(u)?.len();
        (left.len() < all).then_some((u, nullable))
    }

    /// `Array.isArray(e)` on a field path (`Array.isArray(g.codec) ? g.codec.slice() : []`).
    pub(super) fn field_is_array_facts(
        &mut self,
        e: &ast::Expr,
    ) -> (Vec<super::narrow::Fact>, Vec<super::narrow::Fact>) {
        use super::narrow::Fact;
        let pred = crate::body::expr::object_builtins::is_array_ty;
        let Some((token, nullable, u, _)) = self.field_with_members(e) else {
            // A path whose type only its read tells (a field of a view, `globalThis as
            // { codec?: H[] }`): a nullable array is not nullish where the test holds.
            let ty = self.peek_ty(e);
            let array = ty
                .and_then(|t| self.cx.ty.core(t))
                .is_some_and(|c| pred(self.cx, c));
            return match array.then(|| self.field_token(e)).flatten() {
                Some(token) => (vec![Fact::NonNull(token)], vec![]),
                None => (vec![], vec![]),
            };
        };
        if self.cx.union_def(u).is_some() {
            // A member that depends on a type parameter (`T | string[]`) may be an array
            // at some instantiations: the field path is not narrowed (the local path's
            // `generic_member_array_facts` reads such a local through `any`).
            let mut ps = vec![];
            crate::types::collect_params(&self.cx.ty, u, &mut ps);
            if !ps.is_empty() {
                return (vec![], vec![]);
            }
            return self.split_facts(token, nullable, u, &pred, false);
        }
        match nullable && pred(self.cx, u) {
            true => (vec![Fact::NonNull(token)], vec![]),
            false => (vec![], vec![]),
        }
    }

    /// Assigning field path `e` (or its root local) drops the narrowing of it and every path
    /// below it.
    pub(crate) fn unnarrow_fields(&mut self, e: &ast::Expr) {
        for t in self.tokens_from(e) {
            self.unnarrow(t);
        }
        // `xs[i] = v` may be any of its elements.
        if let ast::ExprKind::Index { object, index, .. } = &e.kind {
            if self.path_key(index).is_none() {
                self.elements_moved(object);
            }
        }
    }

    /// The tokens of field path `e` (or of a module variable `e`) and of every path below it.
    fn tokens_from(&mut self, e: &ast::Expr) -> Vec<LocalId> {
        let Some((root, path)) = self.field_path(e, false) else {
            // Assigning a module variable drops its narrowing and its field paths'.
            return self.existing_global_token(e).into_iter().collect();
        };
        let tokens = self.f.field_tokens.iter();
        tokens
            .filter(|t| t.root == root && t.path.starts_with(&path))
            .map(|t| t.token)
            .collect()
    }

    /// A loop may run its body again after it writes a field path (`o.v = 5`, `delete r[k]`):
    /// the narrowing of what `s` writes does not hold inside (or after) it (#1280).
    pub(crate) fn unnarrow_written_in(&mut self, s: &ast::Stmt) {
        for t in self.tokens_written_in(s) {
            self.unnarrow(t);
        }
    }

    /// The tokens of the field paths `s` writes, and of those below them.
    pub(super) fn tokens_written_in(&mut self, s: &ast::Stmt) -> Vec<LocalId> {
        if self.f.field_tokens.is_empty() {
            return vec![];
        }
        let mut paths = vec![];
        super::assigned::written_paths(s, &mut paths);
        for p in &paths {
            if let ast::ExprKind::Index { object, index, .. } = &p.kind {
                if self.path_key(index).is_none() {
                    self.elements_moved(object);
                }
            }
        }
        paths
            .into_iter()
            .flat_map(|p| self.tokens_from(p))
            .collect()
    }

    /// The token of field path `e` if a test in this function made one.
    pub(crate) fn existing_field_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        if self.f.field_tokens.is_empty() {
            return None;
        }
        let (root, path) = self.field_path(e, false)?;
        self.find_token(root, &path)
    }

    /// The tokens of the field paths rooted at local `l`.
    pub(crate) fn field_tokens_of(&self, l: LocalId) -> Vec<LocalId> {
        let tokens = self.f.field_tokens.iter();
        tokens.filter(|t| t.root == l).map(|t| t.token).collect()
    }

    /// The root local and field names of field token `token`.
    pub(crate) fn token_path(&self, token: LocalId) -> Option<(LocalId, &[String])> {
        let mut tokens = self.f.field_tokens.iter();
        tokens
            .find(|t| t.token == token)
            .map(|t| (t.root, t.path.as_slice()))
    }

    /// The local or the token of the field path `e` names, when a test made one.
    pub(crate) fn known_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        if let Some(l) = self.named_local(e) {
            return Some(l);
        }
        let (root, path) = self.field_path(e, false)?;
        self.find_token(root, &path)
    }

    pub(super) fn find_token(&self, root: LocalId, path: &[String]) -> Option<LocalId> {
        let mut tokens = self.f.field_tokens.iter();
        tokens
            .find(|t| t.root == root && t.path == path)
            .map(|t| t.token)
    }

    /// (root local, field names) of `x.a.b` or `x["a"].b` (no `?.`, no calls or other indexes;
    /// parentheses ok). The root may be the token of a module variable (`global_narrow`),
    /// made when `create` (for a test) and missing.
    pub(super) fn field_path(
        &mut self,
        e: &ast::Expr,
        create: bool,
    ) -> Option<(LocalId, Vec<String>)> {
        if let ast::ExprKind::Paren(inner) | ast::ExprKind::NonNull(inner) = &e.kind {
            return self.field_path(inner, create);
        }
        // `x["a"]` (a constant key) is the same path as `x.a`; `x[k]` has `k` on it
        // (`key_narrow`).
        let (object, prop) = match super::expr::member::member_view(e) {
            Some(found) => found,
            None => self.keyed_view(e)?,
        };
        self.member_path(object, &prop, create)
    }

    /// The token of field path `e`, when a test in this function made one.
    pub(super) fn path_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        if self.f.field_tokens.is_empty() {
            return None;
        }
        let (root, path) = self.field_path(e, false)?;
        self.find_token(root, &path)
    }

    fn member_path(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        create: bool,
    ) -> Option<(LocalId, Vec<String>)> {
        // `x!.f` is a path of what `x` holds.
        let mut object = object;
        while let ast::ExprKind::NonNull(x) = &object.kind {
            object = x;
        }
        let (root, mut path) = match &object.kind {
            ast::ExprKind::Member { .. }
            | ast::ExprKind::Index { .. }
            | ast::ExprKind::Paren(_) => self.field_path(object, create)?,
            _ => match self.named_local(object) {
                Some(l) => (l, vec![]),
                None if create => (self.global_token(object)?, vec![]),
                None => (self.existing_global_token(object)?, vec![]),
            },
        };
        path.push(prop.name.clone());
        Some((root, path))
    }

    /// The payload of field value `h`, read in place (lowering checks it is still non-null,
    /// `velt_vir` `place.rs`); used like the field itself would be.
    fn checked_unwrap(
        &mut self,
        h: hir::Expr,
        payload: hir::TyId,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let mode = self.use_mode(payload, want);
        self.mk(H::UnwrapSome(Box::new(h), mode), payload, span)
    }
}
