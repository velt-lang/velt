//! Variables that closures assign are not narrowed. A call (or an `await`, a getter, …) between
//! a check and a use may run a closure that reassigns the variable, so no check proves anything
//! about its later reads: `if (x instanceof Sub) { reset(); x.tail = 1; }` would write past a
//! `Base` object, and `if (g !== null) { clear(); g.m(); }` would call a method on `null`.
//! TypeScript keeps such narrowings (JavaScript then reads `undefined` or throws); Velt drops
//! them for every variable some closure assigns (`assigned::assigned_by_closures`, by name, per
//! function), and an error at a read the check would have allowed says why and how to fix it:
//! test a `const` copy, which nothing can reassign.
//!
//! Null checks of field paths (`k.left !== null`) still narrow: their reads are checked again
//! (`field_narrow`). `instanceof` on a `readonly` field path of such a variable does not.

use rustc_hash::FxHashMap;

use velt_common::{Label, Span};
use velt_syntax::ast;

use super::narrow::Fact;
use super::{FnCx, LocalKind};
use crate::any::Dynamic;
use crate::hir::LocalId;

/// A fact not assumed because a closure assigns its variable: the note for errors at the reads
/// it would have narrowed, and where a closure assigns the variable.
#[derive(Clone)]
pub(crate) struct Refused {
    pub note: String,
    /// The assignment in a closure that refused the fact (none for a `weak` field).
    pub at: Option<Span>,
}

/// The names `assigned_by_closures` found, owned (for `Frame::closure_assigned`).
pub(crate) fn owned(names: super::assigned::Assigned) -> FxHashMap<String, Span> {
    names.into_iter().map(|(n, s)| (n.to_string(), s)).collect()
}

impl FnCx<'_, '_> {
    /// Where a closure assigns local `l` (of this frame, or the variable it captures), if one
    /// does.
    pub(crate) fn closure_assignment(&self, l: LocalId) -> Option<Span> {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => {
                    let name = &f.locals[l.0 as usize].name;
                    return f.closure_assigned.get(name).copied();
                }
            }
        }
        None
    }

    /// Can a call assign the visible variable `name`: does a closure of the function that declares
    /// it, or is it no variable of a function (a module's)? Records no use.
    pub(crate) fn closures_may_assign(&self, name: &str) -> bool {
        let Some(kind) = self.peek_local_kind(name) else {
            return true;
        };
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        !matches!(kind, LocalKind::Const | LocalKind::Using)
            && frames
                .into_iter()
                .any(|f| f.closure_assigned.contains_key(name))
    }

    /// Whether `fact` is about a variable a closure assigns (or an `instanceof` fact about a
    /// field path of one): then it is not assumed, and the reads in its scope are noted.
    pub(crate) fn refuse_fact(&mut self, fact: &Fact) -> bool {
        let (l, class) = match fact {
            Fact::NonNull(l) | Fact::Members(l, _) | Fact::Excludes(l, _) | Fact::NotBool(l, _) => {
                (*l, None)
            }
            Fact::Class(l, t) => (*l, Some(*t)),
            Fact::Literals(l, _) | Fact::HasKey(l, _) => (*l, None),
        };
        // A `weak` local: no fact about it holds (`body::weak_locals`).
        if self.token_path(l).is_none() && self.is_weak_local(l) {
            let name = self.f.locals[l.0 as usize].name.clone();
            let note = super::weak_locals::weak_local_refusal_note(&name);
            let scope = self.f.scopes.last_mut().expect("ICE: no scope");
            if !scope.refused.iter().any(|(x, _)| *x == l) {
                scope.refused.push((l, Refused { note, at: None }));
            }
            return true;
        }
        // A `weak` module `let`'s token: no fact about it holds either (`body::weak_globals`).
        if let Some(name) = self.weak_global_token(l) {
            let note = super::weak_locals::weak_local_refusal_note(&name);
            let scope = self.f.scopes.last_mut().expect("ICE: no scope");
            if !scope.refused.iter().any(|(x, _)| *x == l) {
                scope.refused.push((l, Refused { note, at: None }));
            }
            return true;
        }
        if let Some((root, path)) = self.token_path(l) {
            let path = path.to_vec();
            if self.through_weak_field(root, &path) {
                let name = self.f.locals[root.0 as usize].name.clone();
                let what = format!("{name}.{}", path.join("."));
                let note = weak_refusal_note(&what, path.last().map_or("current", |p| p));
                let scope = self.f.scopes.last_mut().expect("ICE: no scope");
                if !scope.refused.iter().any(|(x, _)| *x == l) {
                    scope.refused.push((l, Refused { note, at: None }));
                }
                return true;
            }
        }
        let (root, path) = match self.token_path(l) {
            None => (l, String::new()),
            // A narrowed nullable field is checked again where it is read.
            Some(_) if class.is_none() => return false,
            Some((root, path)) => (root, format!(".{}", path.join("."))),
        };
        let Some(at) = self.closure_assignment(root) else {
            return false;
        };
        // A null check of the variable itself holds until the next assignment in this
        // function, as in TypeScript; its reads check the value again (`checked_narrowed_read`)
        // in case a closure it called set it in between.
        if path.is_empty() && matches!(fact, Fact::NonNull(_) | Fact::Excludes(..)) {
            return false;
        }
        let name = self.f.locals[root.0 as usize].name.clone();
        let note = self.refusal_note(fact, &name, &format!("{name}{path}"));
        let scope = self.f.scopes.last_mut().expect("ICE: no scope");
        if !scope.refused.iter().any(|(x, _)| *x == l) {
            scope.refused.push((l, Refused { note, at: Some(at) }));
        }
        true
    }

    /// Does the field path `path` from local `root` go through a `weak` field
    /// (`hir::FieldDef::weak`)? Its target may be gone between two reads, so no fact about it
    /// holds.
    fn through_weak_field(&mut self, root: LocalId, path: &[String]) -> bool {
        let mut ty = self.local_ty(root);
        for name in path {
            let t = self.cx.ty.opt_payload(ty).unwrap_or(ty);
            let Some((index, fty)) = self.cx.field_seen_from(t, name, self.owner) else {
                return false;
            };
            if let crate::hir::TyKind::Adt(d, _) = self.cx.ty.kind(t).clone() {
                let weak = (self.cx.adt(d))
                    .and_then(|a| a.fields.get(index as usize))
                    .is_some_and(|f| f.weak);
                if weak {
                    return true;
                }
            }
            ty = fty;
        }
        false
    }

    /// A read of local `l` (of nullable type `ty`, which a closure assigns) that a null check
    /// narrowed: its value, checked again, because a call since the check may have run the
    /// closure. JavaScript would go on with `null` and throw a `TypeError` where it is used
    /// (`cleanupFn()`); Velt stops at the read with one.
    pub(crate) fn checked_narrowed_read(
        &mut self,
        l: LocalId,
        ty: crate::hir::TyId,
        want: super::Want,
        span: Span,
    ) -> crate::hir::Expr {
        let name = self.f.locals[l.0 as usize].name.clone();
        let what = self.cx.ty.nothing_of(ty).map_or("null", |n| match n {
            crate::hir::Nothing::Both => "null or undefined",
            n => n.word(),
        });
        let msg = match self.is_checked_copy(l) {
            // A copy of a checked module variable or field (`checked_copies`).
            true => {
                format!("TypeError: `{name}` was copied from a checked value, but it is {what}")
            }
            false => format!(
                "TypeError: `{name}` was checked, but a closure set it to {what} before this use"
            ),
        };
        let mode = self.use_mode(ty, super::Want::Borrow);
        let h = self.mk(crate::hir::ExprKind::Local(l, mode), ty, span);
        self.checked_present(h, &msg, None, want != super::Want::Move, span)
    }

    /// `e` checked as the operand of a null or truthiness test (or the object of `?.`): a
    /// variable that a closure assigns, a module variable and a narrowed field path are read as
    /// they are, not checked again (the test is what checks them: `state.next?.name` after a
    /// call that set `state.next` to `null` reads `undefined`, as in JavaScript).
    pub(crate) fn test_operand(
        &mut self,
        e: &ast::Expr,
        exp: Option<crate::hir::TyId>,
        want: super::Want,
    ) -> crate::hir::Expr {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if matches!(
            inner.kind,
            ast::ExprKind::Ident(_)
                | ast::ExprKind::Await(_)
                | ast::ExprKind::Member {
                    optional: false,
                    ..
                }
                | ast::ExprKind::Index {
                    optional: false,
                    ..
                }
        ) {
            self.raw_read = Some(inner.span);
        }
        self.null_tested(inner);
        // A test of `(u as M).f`: its truthiness where a `bool` is expected, else its value as
        // it is (`x == null`, `x ?? y`, `x?.f`).
        let test = match exp == Some(self.cx.ty.bool_) {
            true => crate::body::expr::CastTest::Truthy,
            false => crate::body::expr::CastTest::AsIs,
        };
        let test = self.is_cast_member(inner).then_some((inner.span, test));
        let outer = std::mem::replace(&mut self.cast_member_test, test);
        let tested = (exp == Some(self.cx.ty.bool_)).then_some(inner.span);
        let outer_test = std::mem::replace(&mut self.test_span, tested);
        if tested.is_some() {
            if let Some(h) = self.tested_element(inner) {
                (self.test_span, self.cast_member_test) = (outer_test, outer);
                self.raw_read = None;
                return h;
            }
            self.asks_for_element(inner);
        }
        let h = self.expr(e, exp, want);
        self.test_span = outer_test;
        self.cast_member_test = outer;
        self.raw_read = None;
        self.empty_element(h)
    }

    /// Capture `inner` of a variable `name` that a closure assigns was not given the narrowing
    /// `n` the variable has where the closure is created: errors at its reads get the note.
    pub(crate) fn note_dropped_capture(
        &mut self,
        inner: LocalId,
        name: &str,
        n: super::locals::Narrowing,
    ) {
        let fact = match n {
            (_, _, Some(k)) => k.fact(inner),
            (_, Some(vs), _) => Fact::Members(inner, vs),
            (true, _, _) => Fact::NonNull(inner),
            _ => return,
        };
        let Some(at) = self.closure_assignment(inner) else {
            return;
        };
        let note = self.refusal_note(&fact, name, name);
        self.f.scopes[0]
            .refused
            .push((inner, Refused { note, at: Some(at) }));
    }

    /// The note for errors at reads of `what` (`x`, `k.ro`), a variable `name` or a field path
    /// of it, that `fact` would have narrowed.
    fn refusal_note(&mut self, fact: &Fact, name: &str, what: &str) -> String {
        let target = match fact {
            Fact::Class(_, t) => Some(*t),
            Fact::Literals(..) | Fact::NotBool(..) | Fact::HasKey(..) => None,
            Fact::NonNull(l) | Fact::Excludes(l, _) => self.cx.ty.opt_payload(self.local_ty(*l)),
            Fact::Members(l, vs) => match vs.as_slice() {
                [v] => {
                    let ty = self.local_ty(*l);
                    let u = self.cx.ty.core(ty).unwrap_or(ty);
                    self.cx
                        .union_members(u)
                        .and_then(|ms| ms.get(*v as usize).copied())
                }
                _ => None,
            },
        };
        let target = target.map(|t| self.cx.display(t));
        let hint = match fact {
            Fact::Class(..) => target.as_deref().unwrap_or("current"),
            _ => "current",
        };
        let copy = copy_name(hint, name);
        let copied = format!("const {copy} = {what};");
        let fix = match (fact, &target) {
            (Fact::Class(..), Some(class)) => {
                format!("`{copied} if ({copy} instanceof {class}) {{ … }}`")
            }
            (Fact::NonNull(_), _) => format!("`{copied} if ({copy} !== null) {{ … }}`"),
            _ => format!("`{copied}`, then test `{copy}`"),
        };
        let narrowed = match &target {
            Some(t) => format!("narrowed to `{t}`"),
            None => "narrowed".to_string(),
        };
        let subject = if what == name {
            "it".to_string()
        } else {
            format!("`{what}`")
        };
        format!(
            "`{name}` is assigned in a closure, so {subject} is not {narrowed} here: a call may run the closure between the check and this use; test a `const` copy instead: {fix}"
        )
    }

    /// A read of local (or field token) `l` at `span`: an error there gets the note of a fact
    /// about `l` that was not assumed.
    pub(crate) fn note_refused_read(&mut self, l: LocalId, span: Span) {
        // In a closure, a captured variable's facts were refused where the closure is created.
        let mut l = l;
        let mut found = None;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            found = f.scopes.iter().rev().find_map(|s| {
                let r = s.refused.iter().find(|(x, _)| *x == l);
                r.map(|(_, r)| r.clone())
            });
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) if found.is_none() => l = c.outer,
                _ => break,
            }
        }
        if let Some(r) = found {
            self.refused_reads.push((span, r));
        }
    }

    /// Adds the notes of refused facts to the errors (from `diags[start..]`) at the reads they
    /// would have narrowed: an error on the read itself (`f(x)`), or on what follows it
    /// (`x.tail`, `g.m()`).
    pub(crate) fn note_refused_facts(&mut self, start: usize) {
        let reads = std::mem::take(&mut self.refused_reads);
        for d in self.cx.diags.iter_mut().skip(start) {
            let Some(p) = d.labels.first().map(|l| l.span) else {
                continue;
            };
            let hit = reads
                .iter()
                .find(|(r, _)| r.file == p.file && p.lo <= r.hi + 2 && p.hi >= r.lo);
            if let Some((_, r)) = hit {
                if !d.notes.contains(&r.note) {
                    if let Some(at) = r.at {
                        d.labels.push(Label {
                            span: at,
                            message: "assigned in a closure here".to_string(),
                        });
                    }
                    d.notes.push(r.note.clone());
                }
            }
        }
    }
}

/// The note for errors at reads of `what` (`n.parent`), a field path through a `weak` field,
/// that a test would have narrowed; `field` names the copy.
fn weak_refusal_note(what: &str, field: &str) -> String {
    let copy = copy_name(field, "");
    format!(
        "`{what}` goes through a `weak` field, whose target may be gone between two reads, so a test does not narrow it: test a `const` copy instead: `const {copy} = {what}; if ({copy} !== null) {{ … }}`"
    )
}

/// A name for the `const` copy of `name`: `hint` with a lowercase first letter (`Sub` → `sub`),
/// unless that is `name` itself.
fn copy_name(hint: &str, name: &str) -> String {
    let mut chars = hint.chars();
    let lower: String = match chars.next() {
        Some(c) if c.is_alphabetic() => c.to_lowercase().chain(chars).collect(),
        _ => "current".to_string(),
    };
    let ok = lower.chars().all(|c| c.is_alphanumeric() || c == '_');
    match (ok, lower == name) {
        (true, false) => lower,
        _ => format!("{name}Copy"),
    }
}

impl FnCx<'_, '_> {
    /// Is `let name: T;` (`ann`, without an initializer) a variable a closure assigns, whose
    /// type does not hold `undefined` (as `any` and `unknown` do)? JavaScript reads `undefined` from it until it is
    /// assigned, and TypeScript does not check reads in closures (nor `x!`) for that; Velt holds
    /// it as a `T | undefined` that starts `undefined` and checks each read
    /// ([`Self::late_let_read`]).
    pub(crate) fn late_let(
        &self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<crate::hir::TyId>,
        uninit: bool,
    ) -> bool {
        let Some(t) = ann else { return false };
        uninit
            && v.kind == ast::VarKind::Let
            && !self.cx.ty.is_bottom(t)
            && t != self.cx.ty.unit
            && !self.cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined())
            && !matches!(self.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Unknown))
            && self.f.closure_assigned.contains_key(&name.name)
    }

    /// Is local `l` (of this frame, or the variable it captures) a late `let`
    /// ([`Self::late_let`])?
    pub(crate) fn is_late_let(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return f.late_lets.contains(&l),
            }
        }
        false
    }

    /// A read of late `let` `l` (its type `ty` is the `T | undefined` it is held as): its `T`,
    /// or a panic when nothing has assigned it yet (where JavaScript would read `undefined`).
    pub(crate) fn late_let_read(
        &mut self,
        l: LocalId,
        ty: crate::hir::TyId,
        want: super::Want,
        span: Span,
    ) -> crate::hir::Expr {
        let name = self.f.locals[l.0 as usize].name.clone();
        let msg = format!("TypeError: `{name}` was read before it was assigned");
        let mode = self.use_mode(ty, super::Want::Borrow);
        let h = self.mk(crate::hir::ExprKind::Local(l, mode), ty, span);
        self.checked_present(h, &msg, None, want != super::Want::Move, span)
    }
}
