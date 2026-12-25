//! Locals, block scopes, and name lookup across closure frames (creating captures).

use velt_syntax::ast;

use super::cast_narrowed::tested;
use super::expr::index_locals::Held;
use super::narrow::literal_facts::{scope_known, Known};
use super::narrow::Fact;

/// Per open scope: its non-null locals, union member facts and subclass facts (see
/// `FnCx::narrow_state`).
pub(crate) type NarrowState = Vec<(
    Vec<LocalId>,
    Vec<(LocalId, Vec<u32>)>,
    Vec<(LocalId, Known)>,
    Vec<(LocalId, Excluded)>,
)>;

/// What a local is narrowed to: non-null, union members, a subclass (or string literals).
pub(crate) type Narrowing = (bool, Option<Vec<u32>>, Option<Known>);
use super::scopes::{add_known_keys, keep_known_keys, known_keys};
use super::{CaptureCx, Excluded, FnCx, Frame, LocalKind, Scope};
use crate::ctx::Item;
use crate::hir::{LocalDef, LocalId, TyId};
use velt_common::Span;

pub(in crate::body) fn frame_lookup(f: &Frame, name: &str) -> Option<LocalId> {
    f.scopes
        .iter()
        .rev()
        .find_map(|s| s.names.get(name).copied())
}

/// Narrowing of local `l` in frame `f`: (non-null, union members, subclass).
fn frame_narrowing(f: &Frame, l: LocalId) -> Narrowing {
    let non_null = f.scopes.iter().any(|s| s.narrowed.contains(&l));
    let members = f.scopes.iter().rev().find_map(|s| {
        s.members
            .iter()
            .rev()
            .find(|(x, _)| *x == l)
            .map(|(_, vs)| vs.clone())
    });
    (non_null, members, scope_known(&f.scopes, l).cloned())
}

/// The subclass local `l` is narrowed to in `scopes` (the innermost fact).
fn scope_class(scopes: &[Scope], l: LocalId) -> Option<TyId> {
    scope_known(scopes, l)?.class()
}

/// Capture `outer` into closure frame `f` with `outer`'s narrowing where the closure is created
/// (`narrowing`): a by-value capture copies the narrowed value, a by-reference one is used
/// during the call only, and the closure itself may not assign it (`FnCx::check_capture_assign`).
fn add_narrowed_capture(
    f: &mut Frame,
    name: &str,
    outer: LocalId,
    ty: TyId,
    span: Span,
    narrowing: Narrowing,
) -> LocalId {
    let inner = add_capture(f, name, outer, ty, span);
    let (non_null, members, class) = narrowing.clone();
    let root = &mut f.scopes[0];
    if non_null {
        root.narrowed.push(inner);
    }
    let narrowed = non_null || members.is_some() || class.is_some();
    if let Some(vs) = members {
        root.members.push((inner, vs));
    }
    if let Some(t) = class {
        root.classes.push((inner, t));
    }
    if let Some(c) = f.captures.last_mut() {
        c.narrowed = narrowed;
        c.start = narrowing;
    }
    inner
}

fn add_capture(f: &mut Frame, name: &str, outer: LocalId, ty: TyId, span: Span) -> LocalId {
    let inner = LocalId(f.locals.len() as u32);
    f.locals.push(LocalDef {
        name: name.to_string(),
        ty,
        mutable: false,
        boxed: false,
        weak: false,
        cursor: false,
        span,
    });
    f.kinds.push(LocalKind::Capture);
    f.captures.push(CaptureCx {
        outer,
        inner,
        mutated: false,
        mutated_at: None,
        replaced: false,
        narrowed: false,
        start: (false, None, None),
        keys: vec![],
    });
    f.scopes[0].names.insert(name.to_string(), inner);
    inner
}

impl FnCx<'_, '_> {
    /// `e`, an expression checked outside any body (a parameter's or a field's default),
    /// placed in this one: its temporaries, numbered from 0 in a frame no body has
    /// (`visit::detached_locals`), become new locals of this body instead of naming this body's
    /// own locals with the same ids.
    pub(crate) fn adopt_detached(&mut self, mut e: crate::hir::Expr) -> crate::hir::Expr {
        let declared = crate::visit::detached_locals(&mut e);
        if declared.is_empty() {
            return e;
        }
        let error = self.cx.ty.error;
        let map: Vec<LocalId> = declared
            .into_iter()
            .map(|d| {
                let ty = d.ty.unwrap_or(error);
                self.new_local(d.name(), ty, d.mutable, e.span, LocalKind::Temp)
            })
            .collect();
        crate::visit::remap_expr_locals(&mut e, &map);
        e
    }

    pub fn new_local(
        &mut self,
        name: &str,
        ty: TyId,
        mutable: bool,
        span: Span,
        kind: LocalKind,
    ) -> LocalId {
        let id = LocalId(self.f.locals.len() as u32);
        self.f.locals.push(LocalDef {
            name: name.to_string(),
            ty,
            mutable,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        });
        self.f.kinds.push(kind);
        id
    }

    /// Declare a named local in the innermost scope (reports same-scope redeclaration).
    pub fn declare_local(&mut self, ident: &ast::Ident, ty: TyId, kind: LocalKind) -> LocalId {
        let mutable = matches!(kind, LocalKind::Let);
        self.declare_local_mut(ident, ty, kind, mutable)
    }

    pub fn declare_local_mut(
        &mut self,
        ident: &ast::Ident,
        ty: TyId,
        kind: LocalKind,
        mutable: bool,
    ) -> LocalId {
        let id = self.new_local(&ident.name, ty, mutable, ident.span, kind);
        let scope = self.f.scopes.last_mut().expect("ICE: no scope");
        if scope.names.contains_key(&ident.name) {
            self.cx.err(
                format!("cannot redeclare block-scoped variable `{}`", ident.name),
                ident.span,
            );
        }
        self.f
            .scopes
            .last_mut()
            .expect("ICE: no scope")
            .names
            .insert(ident.name.clone(), id);
        self.rec_local_decl(id);
        if self.forward.running() {
            self.forward.declared(ident.span);
        }
        id
    }

    /// Does a local named `name` (of this function or an enclosing one) hide the module-level
    /// item of that name here? Unlike [`Self::lookup_local`], nothing is captured.
    pub fn local_hides(&self, name: &str) -> bool {
        frame_lookup(&self.f, name).is_some()
            || self.outer.iter().any(|f| frame_lookup(f, name).is_some())
    }

    /// A local visible here: the current frame's, or one of an enclosing function (which is then
    /// captured by every closure frame in between).
    /// Is `name` a local of this function's frame (no capture is recorded)?
    /// The literal elements of the mixed `[…] as const` the local `name` holds
    /// (`Frame::as_const_tuples`), in this function or an enclosing one: `Some(None)` for a
    /// local holding anything else, `None` when no local has that name. The literals give the
    /// element types; the values are read from the array.
    pub(crate) fn local_as_const_tuple(&self, name: &str) -> Option<Option<&[ast::Expr]>> {
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        frames.into_iter().find_map(|f| {
            let l = frame_lookup(f, name)?;
            Some(f.as_const_tuples.get(&l).map(|v| &v[..]))
        })
    }

    pub(crate) fn declares_here(&self, name: &str) -> bool {
        frame_lookup(&self.f, name).is_some()
    }

    /// The local `name` names in this function, without using it.
    pub(crate) fn declared_local(&self, name: &str) -> Option<LocalId> {
        frame_lookup(&self.f, name)
    }

    pub fn lookup_local(&mut self, name: &str, span: Span) -> Option<LocalId> {
        if let Some(l) = frame_lookup(&self.f, name) {
            if !self.f.late.caps.is_empty() {
                self.late_lookup(None, l, l, name, span);
            }
            if self.forward.running() {
                self.forward.read(self.f.locals[l.0 as usize].span);
            }
            return Some(l);
        }
        let j = (0..self.outer.len())
            .rev()
            .find(|&j| frame_lookup(&self.outer[j], name).is_some())?;
        let prev = frame_lookup(&self.outer[j], name).expect("ICE: found");
        if self.forward.running() {
            self.forward
                .read(self.outer[j].locals[prev.0 as usize].span);
        }
        // A member of a recursive closure group, inside the group: the member's hidden local.
        let (j, mut prev) = match self.group_peer(j, prev, name, span) {
            Some((k, l)) if k == self.outer.len() => return Some(l),
            Some((k, l)) => (k, l),
            None => (j, prev),
        };
        let declared = (j, prev);
        // A capture of a `weak` variable is one too: it holds its own reference to the slot
        // (velt_vir `weak_fields`), and every read of it is a `WeakRead`.
        let weak = self.outer[j].locals[prev.0 as usize].weak;
        let mut ty = self.outer[j].locals[prev.0 as usize].ty;
        // A variable some closure assigns is not narrowed in the closures that capture it: the
        // check outside may no longer hold when they run (TS does not narrow it there either).
        let by_closure = self.assigned_by_closure_in(j, prev);
        let assigned = by_closure || self.assigned_after(j, prev, span.lo);
        // What a closure assigning the variable keeps the closure from seeing (for the note).
        let dropped = by_closure.then(|| frame_narrowing(&self.outer[j], prev));
        let none: Narrowing = (false, None, None);
        let mut narrowing = match assigned {
            true => none.clone(),
            false => frame_narrowing(&self.outer[j], prev),
        };
        // A captured closure `const` is still that closure: a call through the capture fills
        // in its parameters' defaults (`FnCx::call_value`).
        let closure = self.outer[j].closure_consts.get(&prev).copied();
        let named = self.outer[j].fn_consts.get(&prev).cloned();
        let value = self.outer[j].fn_values.get(&prev).copied();
        let method = self.outer[j].method_values.contains(&prev);
        // (A closure may run after what a variable is assigned later.)
        let index_read = self.outer[j].always_index_read(prev);
        // A read-only array or collection (or a number-keyed record) is one in the closures that
        // capture it too.
        let marks = self.outer[j].local_marks.get(&prev).copied();
        // A trusted local (`record_present`) is one in the closures that capture it too.
        let trusted = self.outer[j].trusted_locals.get(&prev).copied();
        let key_read = self.outer[j].key_locals.get(&prev).cloned();
        let key_const = self.outer[j].key_consts.get(&prev).cloned();
        let late = super::expr::catch_any::late_in(&self.outer[j], prev);
        let keys = match assigned {
            true => vec![],
            false => known_keys(&self.outer[j].scopes, prev),
        };
        for idx in j + 1..self.outer.len() {
            let f = &mut self.outer[idx];
            prev = add_narrowed_capture(f, name, prev, ty, span, narrowing);
            add_known_keys(f, prev, &keys);
            f.locals[prev.0 as usize].weak = weak;
            if let Some(c) = closure {
                f.closure_consts.insert(prev, c);
            }
            if let Some(n) = &named {
                f.fn_consts.insert(prev, n.clone());
            }
            if let Some(d) = value {
                f.fn_values.insert(prev, d);
            }
            if method {
                f.method_values.insert(prev);
            }
            if index_read {
                f.index_reads.insert(prev, vec![Held::ALWAYS]);
            }
            if let Some(m) = marks {
                f.local_marks.insert(prev, m);
            }
            if let Some(v) = trusted {
                f.trusted_locals.insert(prev, v);
            }
            if let Some(r) = &key_read {
                f.key_locals.insert(prev, r.clone());
            }
            if let Some(t) = &key_const {
                f.key_consts.insert(prev, t.clone());
            }
            if late {
                f.unset_lets.insert(prev);
            }
            ty = f.locals[prev.0 as usize].ty;
            narrowing = match assigned {
                true => none.clone(),
                false => frame_narrowing(f, prev),
            };
        }
        let inner = add_narrowed_capture(&mut self.f, name, prev, ty, span, narrowing);
        add_known_keys(&mut self.f, inner, &keys);
        self.f.locals[inner.0 as usize].weak = weak;
        if late {
            self.f.unset_lets.insert(inner);
        }
        if let Some(n) = dropped {
            self.note_dropped_capture(inner, name, n);
        }
        if let Some(c) = closure {
            self.f.closure_consts.insert(inner, c);
        }
        if let Some(n) = named {
            self.f.fn_consts.insert(inner, n);
        }
        if let Some(d) = value {
            self.f.fn_values.insert(inner, d);
        }
        if method {
            self.f.method_values.insert(inner);
        }
        if index_read {
            self.f.index_reads.insert(inner, vec![Held::ALWAYS]);
        }
        if let Some(m) = marks {
            self.f.local_marks.insert(inner, m);
        }
        if let Some(v) = trusted {
            self.f.trusted_locals.insert(inner, v);
        }
        if let Some(r) = key_read {
            self.f.key_locals.insert(inner, r);
        }
        if let Some(t) = key_const {
            self.f.key_consts.insert(inner, t);
        }
        self.late_lookup(Some(declared.0), declared.1, inner, name, span);
        Some(inner)
    }

    /// Lookup without creating captures (for "is this name a local?" questions).
    /// The type of the visible local `name` (in this frame or an enclosing one), without
    /// recording a use.
    pub fn peek_local_ty(&self, name: &str) -> Option<TyId> {
        if let Some(l) = frame_lookup(&self.f, name) {
            return Some(self.f.locals[l.0 as usize].ty);
        }
        self.outer
            .iter()
            .rev()
            .find_map(|f| frame_lookup(f, name).map(|l| f.locals[l.0 as usize].ty))
    }

    /// The closure the visible `const` named `name` holds (`closure_consts`), if it is one.
    pub fn local_closure_const(&self, name: &str) -> Option<crate::hir::DefId> {
        let (f, l) = self.peek_local(name)?;
        f.closure_consts.get(&l).copied()
    }

    /// How the visible local `name` was declared (`const`, `using`, …), looking through the
    /// captures of enclosing closures, without recording a use.
    pub(crate) fn peek_local_kind(&self, name: &str) -> Option<super::LocalKind> {
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            if let Some(l) = frame_lookup(f, name) {
                let k = f.kinds[l.0 as usize];
                if k != super::LocalKind::Capture {
                    return Some(k);
                }
            }
        }
        None
    }

    /// The literal of the visible local `const` named `name` (see `Frame::const_lits`), without
    /// recording a use.
    pub fn peek_const_lit(&self, name: &str) -> Option<ast::SignedLit> {
        let (f, l) = self.peek_local(name)?;
        f.const_lits.get(&l).cloned()
    }

    /// The groups and flags of the regex the visible local `name` holds (see
    /// `Frame::regex_consts`), looking through captures, without recording a use.
    pub(super) fn peek_regex_local(&self, name: &str) -> Option<(usize, String)> {
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            if let Some(l) = frame_lookup(f, name) {
                if f.kinds[l.0 as usize] != super::LocalKind::Capture {
                    return f.regex_consts.get(&l).cloned();
                }
            }
        }
        None
    }

    /// The class of the value the visible `const` local `name` holds, when it was initialized
    /// with `new C(…)` (see `Frame::new_consts`), looking through captures, without recording a
    /// use.
    pub(super) fn peek_new_const(&self, name: &str) -> Option<TyId> {
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            if let Some(l) = frame_lookup(f, name) {
                if f.kinds[l.0 as usize] != super::LocalKind::Capture {
                    return f.new_consts.get(&l).copied();
                }
            }
        }
        None
    }

    /// The frame declaring the visible local `name`, and the local's id there (no capture is
    /// made).
    pub(super) fn peek_local(&self, name: &str) -> Option<(&Frame, LocalId)> {
        if let Some(l) = frame_lookup(&self.f, name) {
            return Some((&self.f, l));
        }
        self.outer
            .iter()
            .rev()
            .find_map(|f| frame_lookup(f, name).map(|l| (f, l)))
    }

    pub fn is_local_name(&self, name: &str) -> bool {
        frame_lookup(&self.f, name).is_some()
            || self.outer.iter().any(|f| frame_lookup(f, name).is_some())
    }

    /// A module-level (or visible nested) item named `name`, used as a value at `at` (a name
    /// imported with `import type` is reported).
    pub fn lookup_item(&mut self, name: &str, at: Span) -> Option<Item> {
        let item = self.cx.lookup_item_at(self.module, name, at);
        self.cx.rec_item(at, item);
        let scope = &self.cx.scopes[self.module];
        if item.is_some() && scope.type_only.contains(name) {
            // The value meaning of a name that is a type too, if any, after the error
            // (`crate::type_meanings`): no second error for the same use.
            let value = (scope.items.get(&crate::type_meanings::type_only_key(name))).copied();
            self.cx.type_only_value(self.module, name, at);
            return value.or(item);
        }
        item
    }

    /// A scope for narrowing only (it ends where the enclosing one does).
    pub fn push_scope(&mut self) {
        let hi = self.f.scopes.last().map_or(0, |s| s.hi);
        self.push_scope_until(hi);
    }

    /// A block scope ending at source offset `hi`.
    pub fn push_scope_until(&mut self, hi: u32) {
        self.f.scopes.push(Scope {
            hi,
            ..Scope::default()
        });
    }

    pub fn pop_scope(&mut self) {
        if let Some(s) = self.f.scopes.pop() {
            self.report_untyped_lets(s.names.values().copied());
            self.rec_scope(&s);
        }
    }

    pub fn is_narrowed(&self, l: LocalId) -> bool {
        self.f.scopes.iter().any(|s| s.narrowed.contains(&l))
    }

    /// Assume `fact` in the innermost scope (member sets intersect with what is known).
    pub fn narrow(&mut self, fact: &Fact) {
        if self.refuse_fact(fact) {
            return;
        }
        self.f.moved_elements.remove(&fact.local());
        if let Some(&at) = self.f.token_tests.get(&fact.local()) {
            self.innermost_scope().tested_at.push((fact.local(), at));
        }
        self.note_tested(fact.local());
        match fact {
            Fact::NonNull(l) => self.innermost_scope().narrowed.extend([*l, tested(*l)]),
            Fact::Excludes(l, crate::hir::Nothing::Both) => {
                self.innermost_scope().narrowed.push(*l)
            }
            Fact::Excludes(l, n) => {
                let other = match n {
                    crate::hir::Nothing::Null => crate::hir::Nothing::Undefined,
                    _ => crate::hir::Nothing::Null,
                };
                let both = self.excludes(*l, other);
                let scope = self.innermost_scope();
                scope.excluded.push((*l, Excluded::Nothing(*n)));
                if both {
                    scope.narrowed.extend([*l, tested(*l)]);
                }
            }
            Fact::NotBool(l, b) => self.exclude_bool(*l, *b),
            Fact::HasKey(l, k) => {
                let known = (*l, Excluded::Lacks(*k));
                self.innermost_scope().excluded.push(known);
            }
            Fact::Members(l, vs) => {
                let vs = match self.allowed_members(*l) {
                    Some(cur) => vs.iter().copied().filter(|v| cur.contains(v)).collect(),
                    None => vs.clone(),
                };
                self.innermost_scope().members.push((*l, vs));
            }
            Fact::Class(l, t) => self.innermost_scope().classes.push((*l, Known::As(*t))),
            Fact::Literals(l, vs) => {
                let known = Known::Literals(self.still_literals(*l, vs));
                self.innermost_scope().classes.push((*l, known));
            }
        }
    }

    /// The subclass a local is narrowed to here by `instanceof` (`None`: not narrowed).
    pub fn narrowed_class(&self, l: LocalId) -> Option<TyId> {
        scope_class(&self.f.scopes, l)
    }

    /// What the visible local `name` is narrowed to where it is declared or captured
    /// (`narrowed_class`), without recording a use.
    pub(super) fn peek_known(&self, name: &str) -> Option<Known> {
        let (f, l) = self.peek_local(name)?;
        scope_known(&f.scopes, l).cloned()
    }

    /// Records that `l` holds only the union variants `vs` from here to the end of the scope.
    pub(crate) fn narrow_members(&mut self, l: LocalId, vs: Vec<u32>) {
        self.innermost_scope().members.push((l, vs));
    }

    /// Does union local `l` hold the member it is narrowed to because it was assigned to it?
    pub(crate) fn holds_assigned_member(&self, l: LocalId) -> bool {
        self.f.scopes.iter().any(|s| s.held.contains(&l))
    }

    pub(super) fn innermost_scope(&mut self) -> &mut super::Scope {
        self.f.scopes.last_mut().expect("ICE: no scope")
    }

    /// The variants a union local is narrowed to here (`None`: not narrowed).
    pub fn allowed_members(&self, l: LocalId) -> Option<Vec<u32>> {
        self.f.scopes.iter().rev().find_map(|s| {
            s.members
                .iter()
                .rev()
                .find(|(x, _)| *x == l)
                .map(|(_, vs)| vs.clone())
        })
    }

    /// Is some union local narrowed to none of its members here (so this code cannot run)?
    pub fn exhausted_union_local(&self) -> bool {
        let locals: Vec<LocalId> = self
            .f
            .scopes
            .iter()
            .flat_map(|s| s.members.iter().map(|(l, _)| *l))
            .collect();
        locals.into_iter().any(|l| {
            let nullable = self.cx.ty.opt_payload(self.local_ty(l)).is_some()
                || self.f.nullable_paths.contains(&l);
            self.allowed_members(l).is_some_and(|vs| vs.is_empty())
                && (!nullable || self.is_narrowed(l))
        })
    }

    /// The narrowing facts of every open scope, so sibling branches (`if`/`else`, ternary and
    /// `match` arms) are each checked from the state before them: a reassignment in one branch
    /// does not affect its siblings.
    pub fn narrow_state(&self) -> NarrowState {
        self.f
            .scopes
            .iter()
            .map(|s| {
                (
                    s.narrowed.clone(),
                    s.members.clone(),
                    s.classes.clone(),
                    s.excluded.clone(),
                )
            })
            .collect()
    }

    /// [`narrow_state`](Self::narrow_state) for the outermost `depth` scopes only, with what
    /// the inner ones hold folded into the last of them: the state a jump out to code at that
    /// depth (a `break` out of a `switch`) carries there.
    pub fn narrow_state_at(&self, depth: usize) -> NarrowState {
        folded(self.narrow_state(), depth)
    }

    /// The facts the innermost scope holds now about locals declared outside it: what a branch
    /// that ends here passes on to the code after it (assumed at its start and not undone by an
    /// assignment since, or established by its own statements).
    pub fn scope_end_facts(&mut self) -> Vec<Fact> {
        let Some(s) = self.f.scopes.last() else {
            return vec![];
        };
        let outer = |l: &LocalId| !s.names.values().any(|x| x == l);
        let narrowed = s
            .narrowed
            .iter()
            .filter(|l| self.f.locals.get(l.0 as usize).is_some() && outer(l))
            .map(|l| match s.narrowed.contains(&tested(*l)) {
                true => Fact::NonNull(*l),
                false => Fact::Excludes(*l, crate::hir::Nothing::Both),
            });
        let excluded = s
            .excluded
            .iter()
            .filter(|(l, _)| outer(l))
            .map(|(l, x)| x.fact(*l));
        let members = s
            .members
            .iter()
            .filter(|(l, _)| outer(l))
            .map(|(l, vs)| Fact::Members(*l, vs.clone()));
        let classes = s
            .classes
            .iter()
            .filter(|(l, _)| outer(l))
            .map(|(l, k)| k.fact(*l));
        let facts: Vec<Fact> = narrowed
            .chain(excluded)
            .chain(members)
            .chain(classes)
            .collect();
        for f in &facts {
            self.note_passed_on(f.local());
        }
        facts
    }

    pub fn restore_narrowing(&mut self, st: &NarrowState) {
        for (s, (n, m, c, x)) in self.f.scopes.iter_mut().zip(st) {
            s.narrowed = n.clone();
            s.members = m.clone();
            s.classes = c.clone();
            s.excluded = x.clone();
        }
        self.keep_capture_narrowing();
    }

    /// The narrowing each capture starts with, in the closure's outermost scope again: a state
    /// saved before the capture was made (at the start of a branch the closure first names the
    /// variable in) does not hold it, yet it holds in the whole body.
    fn keep_capture_narrowing(&mut self) {
        let f = &mut self.f;
        let Some(root) = f.scopes.first_mut() else {
            return;
        };
        keep_known_keys(root, &f.captures);
        for c in f.captures.iter().filter(|c| c.narrowed) {
            let (non_null, members, class) = &c.start;
            if *non_null && !root.narrowed.contains(&c.inner) {
                root.narrowed.extend([c.inner, tested(c.inner)]);
            }
            if let Some(vs) = members {
                if !root.members.iter().any(|(l, _)| *l == c.inner) {
                    root.members.push((c.inner, vs.clone()));
                }
            }
            if let Some(t) = class {
                if !root.classes.iter().any(|(l, _)| *l == c.inner) {
                    root.classes.push((c.inner, t.clone()));
                }
            }
        }
    }

    /// After sibling branches that both continue: keep only the facts `other` (the state at the
    /// end of the other branch) still has.
    pub fn meet_narrowing(&mut self, other: &NarrowState) {
        // Wherever `other` recorded it: a branch that assigns a variable narrowed outside it
        // records what the new value is in a scope of its own.
        let non_null = |l: &LocalId| other.iter().any(|s| s.0.contains(l));
        let members = |f: &(LocalId, Vec<u32>)| {
            let mut sets = (other.iter().flat_map(|s| &s.1)).filter(|g| g.0 == f.0);
            // It can be the members every one of them allows.
            sets.next().is_some_and(|first| {
                let rest: Vec<_> = sets.collect();
                (first
                    .1
                    .iter()
                    .filter(|v| rest.iter().all(|g| g.1.contains(v))))
                .all(|v| f.1.contains(v))
            })
        };
        let class = |f: &(LocalId, Known)| other.iter().any(|s| s.2.contains(f));
        let excluded = |f: &(LocalId, Excluded)| other.iter().any(|s| s.3.contains(f));
        for (s, (.., x)) in self.f.scopes.iter_mut().zip(other) {
            // A nothing is ruled out after both branches when each rules it out, by a strict
            // test or by narrowing the local to its value (`NonNull` rules out both).
            let mut kept: Vec<_> = (s.excluded.iter())
                .filter(|f| excluded(f) || (f.1.by_non_null() && non_null(&f.0)))
                .copied()
                .collect();
            for f in x {
                if f.1.by_non_null() && s.narrowed.contains(&f.0) && !kept.contains(f) {
                    kept.push(*f);
                }
            }
            s.excluded = kept;
            s.narrowed.retain(non_null);
            s.members.retain(members);
            s.classes.retain(class);
        }
        self.keep_capture_narrowing();
    }

    /// The local was reassigned: its narrowing no longer holds.
    pub fn unnarrow(&mut self, l: LocalId) {
        self.widened_in_try(l);
        self.unnarrow_assigned(l);
    }

    /// [`unnarrow`](Self::unnarrow) for an assignment of a value it is narrowed to next, which
    /// may keep the narrowing a `try` body started with (`expr::catch_kept`).
    pub fn unnarrow_assigned(&mut self, l: LocalId) {
        let fields = self.field_tokens_of(l);
        for s in &mut self.f.scopes {
            // A field path of `l` names a field of the old object: its facts go too.
            s.narrowed.retain(|x| {
                ![*x, tested(*x)]
                    .iter()
                    .any(|x| *x == l || fields.contains(x))
            });
            s.members.retain(|(x, _)| *x != l && !fields.contains(x));
            s.classes.retain(|(x, _)| *x != l && !fields.contains(x));
            s.held.retain(|x| *x != l);
            s.excluded.retain(|(x, _)| *x != l && !fields.contains(x));
        }
    }

    /// Assigning local `l` at `span`: an error when `l` is a capture that starts narrowed (the
    /// closure may run again with the new value, which the narrowing would not allow). Variables
    /// closures assign are not narrowed (`closure_assigned`), so this is a backstop for an
    /// assignment that analysis would miss.
    pub fn check_capture_assign(&mut self, l: LocalId, span: Span) {
        if !self.f.captures.iter().any(|c| c.inner == l && c.narrowed) {
            return;
        }
        let name = self.f.locals[l.0 as usize].name.clone();
        self.cx.error(
            velt_common::Diagnostic::error(
                format!("cannot assign to `{name}` here: it is narrowed where the closure is created"),
                span,
            )
            .with_note(format!(
                "the closure relies on the check made outside it; copy `{name}` into a local of the closure first"
            )),
        );
    }

    /// Record that a captured variable is given a value inside the closure, itself and not a part
    /// of what it holds.
    pub fn mark_replaced(&mut self, l: LocalId) {
        if let Some(c) = self.f.captures.iter_mut().find(|c| c.inner == l) {
            c.replaced = true;
        }
    }

    /// Record that a captured variable is mutated inside the closure.
    pub fn mark_mutated(&mut self, l: LocalId, span: Span) {
        if let Some(c) = self.f.captures.iter_mut().find(|c| c.inner == l) {
            c.mutated = true;
            c.mutated_at.get_or_insert(span);
        }
        self.f.locals[l.0 as usize].mutable = true;
    }
}

/// The state `st` in the outermost `depth` scopes, with what the inner ones hold in the last.
pub(super) fn folded(mut st: NarrowState, depth: usize) -> NarrowState {
    if depth == 0 || st.len() <= depth {
        return st;
    }
    let inner = st.split_off(depth);
    let last = st.last_mut().expect("ICE: no scope");
    for (n, m, c, x) in inner {
        last.0.extend(n);
        last.1.extend(m);
        last.2.extend(c);
        last.3.extend(x);
    }
    st
}
