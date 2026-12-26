//! What a `switch` matches on (the cases are in `select`).
//!
//! The scrutinee is one of: the discriminant of a discriminated union (`switch (s.kind)`: the
//! union value `s` is matched, each case selects the members whose discriminant has that
//! literal), `typeof x` (each case selects the members with that tag), a union value (literal
//! cases select their member), an enum (`case Dir.Up:` selects the member) or a plain value
//! (literal patterns). The first four are described by *slots* — the members (and `null`) the
//! value can be — which drive narrowing of the case bodies and the exhaustiveness check.

use velt_syntax::ast;

use crate::body::narrow::literal_of;
use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Item;
use crate::hir::{self, DefId, LitValue, LocalId, Nothing, PatKind as P, TyId, TyKind};
use crate::literals::display_lit;

/// How cases select values of the scrutinee.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ScrutKind {
    /// `switch (s.kind)` on a discriminated union: the discriminant of each member (variant order).
    Discriminant(Vec<LitValue>),
    /// `switch (typeof x)`.
    TypeOf,
    /// A union value (literal cases).
    Union,
    /// An enum value (`case E.Member:`).
    Enum(DefId),
    /// Any other value: literal patterns or `==` guards.
    Plain,
}

/// One possible member of the scrutinee (or `null`).
pub(super) struct Slot {
    pub pat: hir::Pat,
    /// Union variant (`None`: the `null` slot, or the only member of a non-union value).
    pub variant: Option<u32>,
    /// The member's type (`None` for `null`).
    pub member: Option<TyId>,
    /// Without a `member`, the nothing it is.
    pub nothing: Option<Nothing>,
    /// How a missing case for this slot is shown (`"rect"`, `Dir.Up`, `null`).
    pub name: String,
}

pub(super) struct Scrut {
    /// The value matched: a place (a temporary is stored in a local first).
    pub expr: hir::Expr,
    pub kind: ScrutKind,
    /// The local that case bodies narrow (a union / nullable local, or the object of `x.kind`).
    pub local: Option<LocalId>,
    /// The type (without its nothings) whose members the slots count: of the object of `x.kind`
    /// also where the value matched is the `kind` read from it (`view_keyed`).
    pub of: TyId,
    pub slots: Vec<Slot>,
    /// Some variants were ruled out by flow narrowing (they have no slot).
    pub partial: bool,
    /// The slot of a `null` the variable's type doesn't show (`crate::body::expr::cast_null`): a
    /// `switch` without a case for it covers the type.
    pub unseen: Option<usize>,
    /// The value matched is the text of `typeof x`, not `x` ([`FnCx::typeof_keyed`]).
    pub keyed: bool,
    /// The discriminant expression as written, for messages.
    pub what: String,
}

impl FnCx<'_, '_> {
    /// [`Self::scrutinee`], where a value that a test narrowed may have changed since
    /// (`checked_copies`): the value as it is, which goes to `default`, or past the `switch`, when
    /// no case takes it (#6099). The bodies still read it as what the test left. Two take the checked
    /// value: a `switch` without `default` that covers it, as nothing says what comes after another,
    /// and one on the `typeof` of one member of a union, as the cases of the others' tags match none.
    pub(super) fn scrutinee_as_is(
        &mut self,
        disc: &ast::Expr,
        has_default: bool,
        pre: &mut Vec<hir::Stmt>,
    ) -> Scrut {
        let read = match &strip_parens(disc).kind {
            ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr,
            } => Some(&**expr).filter(|x| !self.one_member(x)),
            // `switch (j.kind)` of a copy `j`, which JavaScript reads of any object.
            ast::ExprKind::Member {
                object,
                optional: false,
                ..
            } if self.one_member(object) => Some(&**object),
            _ => Some(disc),
        };
        let Some(read) = read.filter(|_| self.has_breakable_narrowing()) else {
            return self.scrutinee(disc, pre);
        };
        if !self.may_read_cleared(read) || !(has_default || self.is_open_value(read)) {
            return self.scrutinee(disc, pre);
        }
        self.used_as_is(read, |s| s.scrutinee(disc, pre))
    }

    /// Is `e` a variable of a union that isn't nullable, narrowed to some of its members?
    fn one_member(&mut self, e: &ast::Expr) -> bool {
        self.named_local(e).is_some_and(|l| {
            let ty = self.local_ty(l);
            self.cx.union_def(ty).is_some() && self.allowed_members(l).is_some()
        })
    }

    /// Is `e` a string or a number, whose values no cases cover?
    fn is_open_value(&mut self, e: &ast::Expr) -> bool {
        self.peek_ty(e).is_some_and(|t| {
            let t = self.cx.ty.core(t).unwrap_or(t);
            t == self.cx.ty.str_ || self.cx.lit_value(t).is_none() && self.cx.ty.is_numeric(t)
        })
    }

    /// Check the `switch` discriminant; statements storing a temporary go to `pre`.
    pub(super) fn scrutinee(&mut self, disc: &ast::Expr, pre: &mut Vec<hir::Stmt>) -> Scrut {
        let what = source_text(disc);
        if let Some(own) = self.asserted_discriminant(disc) {
            return self.scrutinee(&own, pre);
        }
        let tells = std::mem::take(&mut self.index_reads.switch);
        if let Some(h) = self.asserted_value(disc) {
            return self.value_scrut(h, None, what, pre);
        }
        match &strip_parens(disc).kind {
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } if !self.not_a_value(object) && !crate::body::expr::in_optional_chain(object) => {
                // `switch (x.constructor.name)`: the name read, as anywhere else (#4139).
                if let Some(h) = self.ctor_name_read(object, prop, disc.span) {
                    return self.value_scrut(h, None, what, pre);
                }
                if let Some(h) = self.known_key_member(object, prop, Want::Borrow, disc.span) {
                    let local = self.switched_path(disc);
                    return self.value_scrut(h, local, what, pre);
                }
                let obj = self.expr(object, None, Want::Borrow);
                if let Some(values) = self.cx.discriminant_values(obj.ty, &prop.name) {
                    self.rec_discriminant(prop, obj.ty);
                    let local = self.switched(object);
                    let s = self.scrut(obj, ScrutKind::Discriminant(values), local, what, pre);
                    return self.view_keyed(s, prop, pre);
                }
                self.note_tag_test(disc);
                let h = self.member_of(obj, prop, Want::Borrow, disc.span);
                let local = self.switched_path(disc);
                self.value_scrut(h, local, what, pre)
            }
            ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr,
            } => {
                // A global the program does not declare has no value to read (`typeof window`).
                if let Some(tag) = self.global_typeof_value(expr, disc.span) {
                    return self.value_scrut(tag, None, what, pre);
                }
                // On the cast itself: the text, as nothing is narrowed.
                if self.is_null_cast(expr) {
                    let tag = self.typeof_value(expr, disc.span);
                    return self.value_scrut(tag, None, what, pre);
                }
                if let Some((x, ty)) = self.switched_element(expr) {
                    let mut s = self.scrut(x, ScrutKind::TypeOf, None, what, pre);
                    for slot in s.slots.iter_mut().filter(|x| x.member.is_some()) {
                        slot.member = Some(ty);
                        slot.name = format!("\"{}\"", self.cx.typeof_tag(ty));
                    }
                    return s;
                }
                self.asks_for_element(expr);
                let null = self.may_be_cast_null(expr);
                if null {
                    self.null_place(expr);
                }
                let x = self.expr(expr, None, Want::Borrow);
                if self.json_valued(x.ty) {
                    let x = self.json_value_as_any(x);
                    return self.scrut(x, ScrutKind::TypeOf, None, what, pre);
                }
                // A group of a match, or an `s[i]`, that may be missing.
                if self.maybe_missing(&x) {
                    let x = self.missing_option(x);
                    return self.scrut(x, ScrutKind::TypeOf, None, what, pre);
                }
                let local = self.switched(expr);
                let s = self.scrut(x, ScrutKind::TypeOf, local, what, pre);
                match null {
                    true => self.typeof_keyed(s, expr, disc.span, pre),
                    false => s,
                }
            }
            _ if self.may_be_cast_null(disc) || self.is_null_cast(disc) => {
                let local = self.switched(disc);
                let h = self.shown_cast_null(disc, |s, e| s.expr(e, None, Want::Borrow));
                let h = h.unwrap_or_else(|| self.expr(disc, None, Want::Borrow));
                self.note_null_kept(disc);
                let mut s = self.value_scrut(h, local, what, pre);
                let null = |s: &Slot| s.member.is_none();
                s.unseen = s.slots.iter().rposition(null).filter(|&k| k > 0);
                s
            }
            _ => {
                let h = self.expr(disc, None, Want::Borrow);
                // An `s[i]` that may be `undefined`, in a `switch` that can tell (#5927).
                if tells && self.maybe_missing(&h) {
                    let h = self.missing_option(h);
                    return self.value_scrut(h, None, what, pre);
                }
                // A value of a type parameter bounded by a primitive is compared as that
                // primitive (`case 1:` with `T extends number`, #4025), or by a union of its
                // literals as that union, whose cases can cover it; its variable keeps its type.
                let (h, local) = match self.primitive_bound(h.ty) {
                    Some(_) => (self.bound_scrutinee(h), None),
                    None => (h, self.switched(disc)),
                };
                self.value_scrut(h, local, what, pre)
            }
        }
    }

    /// The local, or the token of the module variable or field path, that `e` names and the case
    /// bodies narrow.
    fn switched(&mut self, e: &ast::Expr) -> Option<LocalId> {
        match self.named_local(e) {
            Some(l) => {
                let tested = self.tested_local(e).map_or(l, |(l, _)| l);
                Some(self.switched_view(tested))
            }
            None => (self.switched_global(e)).or_else(|| self.switched_path(e)),
        }
    }

    /// The token of field path `e` of a union type (`switch (o.shape.kind)`). A body may change
    /// what is there (`case "idle": this.start(); return this.state.kind;`), so its reads take
    /// the member only where the union won't do, as those of a path tested through `x!`.
    fn switched_path(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let path = matches!(
            strip_parens(e).kind,
            ast::ExprKind::Member { .. } | ast::ExprKind::Index { .. }
        );
        if !path || self.not_a_value(e) || crate::body::expr::in_optional_chain(e) {
            return None;
        }
        let (token, _, u, _) = self.field_with_members(e)?;
        self.cx.union_def(u)?;
        let token = self.switched_view(token);
        self.f.asserted_paths.insert(token);
        Some(token)
    }

    /// For editors: the discriminant refers to the field of the union's first member.
    pub(crate) fn rec_discriminant(&mut self, prop: &ast::Ident, u: TyId) {
        let Some(m) = self.cx.union_members(u).and_then(|ms| ms.first().copied()) else {
            return;
        };
        if let (Some((d, _)), Some((i, _))) = (self.adt_of(m), self.cx.field_of(m, &prop.name)) {
            self.cx
                .rec_ref(prop.span, crate::ide::record::Target::Field(d, i));
        }
    }

    /// `switch (s.kind)` on a union that may hold a view (`crate::union_views`): the value
    /// matched is the discriminant read (through the view's getter for a view), each slot's
    /// pattern the one on that value; the slots still narrow `s` in the case bodies.
    fn view_keyed(&mut self, mut s: Scrut, prop: &ast::Ident, pre: &mut Vec<hir::Stmt>) -> Scrut {
        let ScrutKind::Discriminant(values) = &s.kind else {
            return s;
        };
        if self.cx.union_view(s.expr.ty).is_none() {
            return s;
        }
        let values = values.clone();
        let span = s.expr.span;
        let key = match self.union_field(s.expr.clone(), prop, Want::Borrow, span) {
            Ok(k) => k,
            Err(_) => return s,
        };
        let ty = key.ty;
        for slot in &mut s.slots {
            if let Some(v) = slot.variant {
                slot.pat = self.view_key_pat(ty, &values[v as usize], span);
            }
        }
        s.expr = self.place_scrutinee(key, pre);
        s
    }

    /// `switch (typeof x)` on a variable that may hold the `null` of a cast (`cast_null`): the
    /// value matched is the text, which is `"object"` for it; the slots still narrow `x`.
    fn typeof_keyed(
        &mut self,
        mut s: Scrut,
        x: &ast::Expr,
        span: velt_common::Span,
        pre: &mut Vec<hir::Stmt>,
    ) -> Scrut {
        let key = self.typeof_value(x, span);
        let ty = key.ty;
        for slot in &mut s.slots {
            let tag = match slot.member {
                Some(m) => self.cx.typeof_tag(m),
                None => "undefined",
            };
            slot.pat = self.pat(P::Lit(hir::Lit::Str(tag.into())), ty, span);
        }
        s.expr = self.place_scrutinee(key, pre);
        s.keyed = true;
        s
    }

    /// A value scrutinee: a union, an enum or a plain value.
    fn value_scrut(
        &mut self,
        h: hir::Expr,
        local: Option<LocalId>,
        what: String,
        pre: &mut Vec<hir::Stmt>,
    ) -> Scrut {
        // A branded value is compared as its primitive (`case "admin":` on a `UserId`).
        let h = self.unbrand(h);
        let inner = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let kind = if self.cx.union_def(inner).is_some() {
            ScrutKind::Union
        } else {
            match self.cx.ty.kind(h.ty) {
                TyKind::Adt(d, _) if self.cx.enum_info(*d).is_some() => ScrutKind::Enum(*d),
                _ => ScrutKind::Plain,
            }
        };
        self.scrut(h, kind, local, what, pre)
    }

    fn scrut(
        &mut self,
        h: hir::Expr,
        kind: ScrutKind,
        local: Option<LocalId>,
        what: String,
        pre: &mut Vec<hir::Stmt>,
    ) -> Scrut {
        let expr = self.place_scrutinee(h, pre);
        let (slots, partial) = self.slots(&expr, &kind);
        Scrut {
            of: self.cx.ty.core(expr.ty).unwrap_or(expr.ty),
            expr,
            kind,
            local,
            slots,
            partial,
            unseen: None,
            keyed: false,
            what,
        }
    }

    /// `h` itself if it is a place, else a fresh local holding it (a `Let` in `pre`).
    fn place_scrutinee(&mut self, h: hir::Expr, pre: &mut Vec<hir::Stmt>) -> hir::Expr {
        if is_place(&h) || self.cx.ty.is_bottom(h.ty) {
            return h;
        }
        let (ty, span) = (h.ty, h.span);
        let l = self.new_local("<switch>", ty, false, span, LocalKind::Temp);
        pre.push(hir::Stmt {
            kind: hir::StmtKind::Let {
                local: l,
                init: Some(h),
            },
            span,
        });
        let mode = self.use_mode(ty, Want::Borrow);
        self.mk(hir::ExprKind::Local(l, mode), ty, span)
    }

    /// The slots of a scrutinee (and whether narrowing ruled out some variants).
    fn slots(&mut self, s: &hir::Expr, kind: &ScrutKind) -> (Vec<Slot>, bool) {
        let span = s.span;
        match kind {
            // A nullable plain value has a `null` slot and a value slot, so `default` after
            // `case null` sees the value non-null.
            ScrutKind::Plain if self.cx.ty.opt_payload(s.ty).is_some() => {
                self.member_slots(s, kind)
            }
            ScrutKind::Plain => (vec![], false),
            ScrutKind::Enum(d) => {
                let names: Vec<String> = self
                    .cx
                    .enum_info(*d)
                    .map(|e| {
                        e.variants
                            .iter()
                            .map(|v| format!("{}.{}", e.name, v.name))
                            .collect()
                    })
                    .unwrap_or_default();
                let slots = names
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| Slot {
                        pat: self.pat(
                            P::Variant {
                                def: *d,
                                variant: i as u32,
                                args: vec![],
                            },
                            s.ty,
                            span,
                        ),
                        variant: Some(i as u32),
                        member: None,
                        nothing: None,
                        name,
                    })
                    .collect();
                (slots, false)
            }
            _ => self.member_slots(s, kind),
        }
    }

    /// Slots of a union / nullable / `typeof` scrutinee: `null` first, then the live members.
    fn member_slots(&mut self, s: &hir::Expr, kind: &ScrutKind) -> (Vec<Slot>, bool) {
        let live = self.narrowed_live(s);
        let inner = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        let is_union = self.cx.union_def(inner).is_some();
        let mut out = vec![];
        let mut partial = false;
        for (k, (pat, member)) in self.member_patterns(s.ty, s.span).into_iter().enumerate() {
            let nothings = self.nothing_arms(s.ty);
            let variant = match (member, is_union) {
                (Some(_), true) => Some((k - nothings.len()) as u32),
                _ => None,
            };
            // `null | undefined` alone has no value besides its nothings.
            if member == Some(self.cx.ty.never) {
                partial = true;
                continue;
            }
            if variant.is_some_and(|v| live.as_ref().is_some_and(|l| !l.contains(&v))) {
                partial = true;
                continue;
            }
            let nothing = member.is_none().then(|| nothings.get(k).copied()).flatten();
            let name = match (kind, member, variant) {
                (ScrutKind::TypeOf, None, _) => format!("\"{}\"", nothing_tag(nothing)),
                (_, None, _) => "null".to_string(),
                (ScrutKind::Discriminant(vals), _, Some(v)) => display_lit(&vals[v as usize]),
                (ScrutKind::TypeOf, Some(m), _) => format!("\"{}\"", self.cx.typeof_tag(m)),
                (_, Some(m), _) => match self.cx.lit_value(m) {
                    Some(v) => display_lit(&v),
                    None => format!("_: {}", self.cx.display(m)),
                },
            };
            out.push(Slot {
                pat,
                variant,
                member,
                nothing,
                name,
            });
        }
        (out, partial)
    }

    /// The variants a narrowed union local read can hold (`None`: not narrowed).
    fn narrowed_live(&self, s: &hir::Expr) -> Option<Vec<u32>> {
        match &s.kind {
            hir::ExprKind::Local(l, _) => self.allowed_members(*l),
            hir::ExprKind::Global(d) => self.live_global_members(*d),
            hir::ExprKind::UnwrapSome(base, _) => self.narrowed_live(base),
            hir::ExprKind::Downcast(base) if base.ty == s.ty => self.narrowed_live(base),
            _ => None,
        }
    }

    /// Is `e` the object of a member read that is not a value of its own: a type / enum /
    /// module item used as `X.y`, or a builtin global or a member of one (`Number`, `Math`,
    /// `process.env`), whose members `member` reads without checking the object (#1871)?
    pub(crate) fn not_a_value(&self, e: &ast::Expr) -> bool {
        self.is_type_name(e) || self.is_builtin_rooted(e)
    }

    /// Is `e` a builtin global (a name the program doesn't declare, or `Number` and the other
    /// prelude functions with a companion class), or a member path of one?
    fn is_builtin_rooted(&self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Paren(inner) => self.is_builtin_rooted(inner),
            ast::ExprKind::Member {
                object,
                optional: false,
                ..
            } => self.is_builtin_rooted(object),
            ast::ExprKind::Ident(id) if !self.is_local_name(&id.name) => {
                // A prelude function with a companion class (`Number`) has its members there.
                match self.cx.lookup_item_at(self.module, &id.name, id.span) {
                    None => !self.is_namespace(&id.name),
                    Some(it) => self.companion_class(&id.name, it).is_some(),
                }
            }
            _ => false,
        }
    }

    /// Is `e` a name that is not a value (a type / enum / module item used as `X.y`)?
    fn is_type_name(&self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Ident(id) if self.is_namespace(&id.name) => true,
            ast::ExprKind::Ident(id) => {
                !self.is_local_name(&id.name)
                    && self
                        .cx
                        .lookup_item_at(self.module, &id.name, id.span)
                        .is_some_and(|it| match it {
                            Item::Def(d) => {
                                self.cx.global(d).is_none() && self.cx.try_fn(d).is_none()
                            }
                            Item::Alias(_) => true,
                        })
            }
            _ => false,
        }
    }
}

/// `typeof` of a slot's nothing: `typeof null` is `"object"`.
pub(super) fn nothing_tag(nothing: Option<Nothing>) -> &'static str {
    match nothing {
        Some(Nothing::Undefined) => "undefined",
        _ => "object",
    }
}

pub(crate) fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip_parens(inner),
        _ => e,
    }
}

/// A short rendering of a `switch` discriminant / case value for messages.
pub(crate) fn source_text(e: &ast::Expr) -> String {
    match &strip_parens(e).kind {
        ast::ExprKind::Ident(id) => id.name.clone(),
        ast::ExprKind::This => "this".into(),
        ast::ExprKind::Member { object, prop, .. } => {
            format!("{}.{}", source_text(object), prop.name)
        }
        ast::ExprKind::Unary {
            op: ast::UnaryOp::TypeOf,
            expr,
        } => format!("typeof {}", source_text(expr)),
        ast::ExprKind::Lit(ast::Lit::Str(s)) => format!("{s:?}"),
        ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => value.to_string(),
        ast::ExprKind::Lit(ast::Lit::Bool(b)) => b.to_string(),
        _ => match literal_of(e) {
            Some(l) if l.negative => match l.lit {
                ast::Lit::Int { value, .. } => format!("-{value}"),
                ast::Lit::Float { value, .. } => format!("-{value}"),
                _ => "value".into(),
            },
            Some(ast::SignedLit {
                lit: ast::Lit::Float { value, .. },
                ..
            }) => value.to_string(),
            _ => "the value".into(),
        },
    }
}
