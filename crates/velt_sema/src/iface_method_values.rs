//! A function stored as an object-literal property that it isn't written in (`{ setKey:
//! handle.setKey }`, sigx's async engine, a variable, a call's result). Node calls it with the
//! literal as `this` (`o.setKey()`), while Velt keeps the object a method read as a value was
//! read from (#746), so the two differ for a method that reads `this`. Where the value came from
//! isn't followed. A function value not written in the literal (`body/expr/literal_this.rs`
//! `stored_value`) is refused, once every body is checked, when a method that may read `this`
//! has:
//!
//! - the property's name;
//! - the name of a method the value reads directly (`{ run: g.greet }`);
//! - the value's function type (its parameter and result types), when the value isn't a direct
//!   read of a method (whose name says what it is), which covers a method renamed through a
//!   variable or a parameter (`const f = g.greet; { run: f }`).
//!
//! A value of `any` or of a type parameter, which may hold a function, and a function field read
//! (`b.f`), are refused by the property's name only. A name says little: where the value has a
//! function type of its own, a method of that name counts only when a value of its type may be
//! one of the value's ([`may_be_value`]): `frame(): number` of some class is no
//! `(of: string) => string`, whatever a field is called (#8408). A method that may read `this`:
//!
//! - a method of an object literal that uses `this` (`MethodValues::this_slots`);
//! - a class's method (static or not) whose body uses `this` or `super`;
//! - an interface's default body, when it uses them.
//!
//! A getter or a setter is no such method: nothing read by its name is the accessor itself. What a
//! getter that uses `this` returns may still be a method (`get value() { return this.run; }`), so
//! its name counts where its type may hold a function and the program reads a method that uses
//! `this` as a value somewhere (`crate::detached_methods`), as that getter does.
//!
//! Std's own interfaces and classes don't count: their method names (`get`, `add`, `push`) are
//! everywhere, and a std method stored this way throws in Node (an incompatible receiver)
//! rather than giving another result.
//!
//! Any interface's or class's method counts: an adapter fills an interface's slot with the
//! method of the value it adapts, and a subclass's override is called through its base class's
//! slot. A function written in the literal (an arrow, a function expression, a method), a
//! function declared by name and a `const` initialized with an arrow have no `this` of their
//! own. A method value that passes through a function's result or a field and is stored under
//! another name and type is not followed (#3650).
//!
//! A literal of an object type (not one written where an interface is expected, whose slots std
//! and the compiler call as methods) passes itself as `this` only through a call the program
//! writes. Its property is refused only when the program calls a property of that name as a
//! method (`o.f()`, `o?.f()`, `o["f"]()`, `o.f.call(…)`; not a class's own method, which is no
//! literal's property), when it calls one whose name isn't written (`r[k]()` of no array), or
//! when Node calls it without the program writing the call (`toString`, `valueOf`, `toJSON`,
//! `then`). A property only destructured or read and called as a function is no difference.
//!
//! And nothing is refused by a method the program never reads as a value (`crate::detached_methods`):
//! one that is only called is no function a variable, a parameter or a property could hold. The
//! callback a component keeps (`button(id, onClick)` returning `{ id, onClick }`) may then have
//! the type of any class's method. Where the program does read one that uses `this`, the types and
//! the names of those read count: a value read through `any` has lost its type, not its name.
//!
//! A method is read as a value by its name (`o.f` not called), or by a key that isn't written
//! (`o[k]`), and what such a read can give goes by its base ([`Keyed`]): of a class's object, that
//! class's methods and those of the classes above and below it; of a record or an object type's
//! value, an object literal's; of a dynamic value, those of the classes of which an object may be
//! in one (`crate::ownership::dynamic_classes`) and an object literal's; of anything else (a type
//! parameter, an interface), any method. So a `private check()` of a class whose objects no
//! program makes dynamic and nobody reads `check` of is no function a literal could be handed,
//! whatever its type (#8408).
//!
//! The fact is the whole program's: std's stage of a separate check (`crate::units`) and a kept
//! check's reload (`crate::kept_reload`) keep the reads for the check that sees every body.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::collect::static_this::uses_this;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::detached_methods::Detached;
use crate::hir::{self, DefId, TyId, TyKind};

/// What this check gathers while bodies are checked (`ObjectImpls::method_values`).
#[derive(Clone, Debug, Default)]
pub(crate) struct MethodValues {
    /// The interface slots an object literal fills with a method reading `this`.
    pub this_slots: FxHashSet<(DefId, u32)>,
    /// The functions stored as object-literal properties they aren't written in.
    pub reads: Vec<StoredRead>,
    /// The property names the program calls as methods (`o.f()`, `o?.f()`, `o["f"]()`,
    /// `o.f.call(…)`, `o.f.bind(…)`), on any receiver but a class's own method
    /// (`FnCx::note_method_call`).
    pub called: FxHashSet<String>,
    /// The program calls a property whose name isn't written (`o[k]()` of a value that is no
    /// array): any property may be called as a method.
    pub called_computed: bool,
    /// The program reads a function, or a value that may be one, by a key that isn't written
    /// (`o[k]` of no array): any method may be read as a value (`crate::detached_methods`).
    pub read_computed: bool,
    /// The same of a record (`r[k]`) or of an object type's value, which holds an object literal's
    /// methods at most: a class's are no properties of its objects.
    pub record_read_computed: bool,
    /// The same of a dynamic value (`a[k]` of an `any`): a method of an object that may be in one.
    pub read_dynamic: bool,
    /// The same of a class's object (`c[k]`): the classes, whose methods such a read gives.
    pub read_of: FxHashSet<DefId>,
    /// Where the program reads a member by its name (`o.f`, `{ f } = o`; the name's place):
    /// whether every check of it found a field, which no method is (`crate::detached_methods`).
    pub field_reads: FxHashMap<Span, bool>,
}

/// A function not written in an object literal, stored as its property `name`
/// (`body/expr/literal_this.rs` `stored_value`).
#[derive(Clone, Debug)]
pub(crate) struct StoredRead {
    pub name: String,
    /// The value when it is a path (`g.greet`, `f`), for the fix the message suggests.
    pub read: Option<String>,
    pub span: Span,
    /// The methods the value reads directly (`{ run: g.greet }`): checked by their names too.
    pub methods: Vec<String>,
    /// The value's parameter and result types, when it is a function: checked against the
    /// methods reading `this`.
    pub sig: Option<(Vec<TyId>, TyId)>,
    /// The value's own function type, whatever it reads (a field too): a method of the
    /// property's name that no value of this type can be doesn't count ([`may_be_value`]).
    pub own: Option<(Vec<TyId>, TyId)>,
    /// The value is an `any` or a type parameter's, which may hold a function: checked by the
    /// property's name.
    pub dynamic: bool,
    /// The literal is of an object type, not an interface's: only a call the program writes
    /// passes it as `this`, so a property the program never calls as a method is no difference.
    pub plain: bool,
    /// A spread or `...rest` of a `Partial` of this interface copies its method `name`
    /// (`body/expr/partial_own.rs`), an own property of an object literal: no difference unless
    /// one written as the interface, or one converting to it, has a method of that name reading
    /// `this`.
    pub partial_of: Option<DefId>,
}

/// The methods Node's runtime calls on an object without the program writing the call: string
/// and number conversion, `JSON.stringify`, `await`.
const IMPLICIT_CALLS: [&str; 4] = ["toString", "valueOf", "toJSON", "then"];

/// Report the functions stored where a method reading `this` may be (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    // std's stage alone sees part of the program: its unit keeps the reads for the app's stage.
    if cx.makes_unit() {
        return;
    }
    let mut reads = std::mem::take(&mut cx.object_impls.method_values.reads);
    if reads.is_empty() {
        return;
    }
    let (copied, stored) = reads.into_iter().partition(|r| r.partial_of.is_some());
    reads = stored;
    check_copied(cx, copied);
    let ThisMethods {
        names,
        mut sigs,
        getters,
        by_name,
    } = this_methods(cx);
    if names.is_empty() {
        return;
    }
    // A property of an object type's literal that is never called as a method is only ever
    // called as a function (`const { f } = o; f()`), where Node passes no `this` either.
    std_calls(cx, &reads);
    let mv = &cx.object_impls.method_values;
    reads.retain(|r| {
        !r.plain
            || mv.called_computed
            || mv.called.contains(&r.name)
            || IMPLICIT_CALLS.contains(&r.name.as_str())
    });
    if reads.is_empty() {
        return;
    }
    // Before anything is asked of the whole program: a stored function can be refused only for a
    // method (or a getter) of its name, of the name of a method it reads, or of its type.
    let concerned = reads.iter().any(|r| {
        let named = |n: &String| names.contains_key(n) || getters.iter().any(|(g, _)| g == n);
        std::iter::once(&r.name).chain(&r.methods).any(named)
            || (r.sig.as_ref()).is_some_and(|s| sigs.iter().any(|(_, _, m)| m == s))
    });
    if !concerned {
        return;
    }
    let keyed = Keyed::of(cx);
    let detached = Detached::of(cx);
    // The names of the methods the program may take as values: read by that name, or by a key.
    let taken: FxHashSet<&str> = (names.iter())
        .filter(|(n, &literal)| {
            let by_key = |m: &Method| keyed.gives(m);
            detached.has(n, literal) || by_name.get(*n).is_some_and(|of| of.iter().any(by_key))
        })
        .map(|(n, _)| n.as_str())
        .collect();
    if taken.is_empty() {
        return;
    }
    sigs.retain(|(n, ..)| taken.contains(n.as_str()));
    let getters: FxHashSet<String> = (getters.into_iter())
        .filter(|(name, ty)| !names.contains_key(name) && may_hold_fn(cx, *ty))
        .map(|(name, _)| name)
        .collect();
    // In source order, not the order the bodies were checked in, which a check by units changes.
    reads.sort_by_key(|r| (r.span.file, r.span.lo, r.span.hi));
    let mut seen = FxHashSet::default();
    for r in reads {
        if !seen.insert((r.span.file, r.span.lo, r.span.hi)) {
            continue;
        }
        // A method of the name, which a value of this function type may be.
        let fits = |n: &str| match (&r.own, by_name.get(n)) {
            (Some(own), Some(of)) => {
                (of.iter()).any(|m| (m.takes.as_ref()).is_none_or(|t| may_be_value(cx, t, own)))
            }
            _ => true,
        };
        let named = std::iter::once(&r.name).chain(&r.methods).find(|n| {
            taken.contains(n.as_str()) && fits(n.as_str()) || getters.contains(n.as_str())
        });
        // The first method (in source order) of the value's function type.
        let typed = match &r.sig {
            Some(sig) => sigs.iter().find(|(_, _, s)| s == sig).map(|(n, _, _)| n),
            None => None,
        };
        let why = match (named, typed, r.dynamic) {
            (Some(n), ..) if getters.contains(n) => crate::body::expr::StoredWhy::Getter(n),
            (Some(n), ..) => crate::body::expr::StoredWhy::Named(n),
            (None, Some(n), _) => crate::body::expr::StoredWhy::Typed(n),
            // A value of `any` or a type parameter's is checked by its name only: whatever its
            // name, it would refuse every generic or dynamic value of a literal.
            (None, None, _) => continue,
        };
        let d = crate::body::expr::stored_method_error(&r.name, why, r.read.as_deref(), r.span);
        cx.error(d);
    }
}

/// By units: the calls std's code makes of properties of the names in `reads`, or by a key, count as
/// the program's where it has that code, as in a whole-program check, which checks no other.
fn std_calls(cx: &mut Ctx, reads: &[StoredRead]) {
    if cx.units_stage != crate::units::Stage::App || !reads.iter().any(|r| r.plain) {
        return;
    }
    crate::body::lazy_std::prepare_walk(cx);
    let has = |d| crate::units::has_code(cx, d);
    let sums = &cx.unit_sums;
    let computed = sums.called_computed.any(has);
    let called: Vec<String> = (reads.iter().filter(|r| r.plain))
        .filter(|r| sums.called.get(&r.name).is_some_and(|u| u.any(has)))
        .map(|r| r.name.clone())
        .collect();
    let mv = &mut cx.object_impls.method_values;
    mv.called_computed |= computed;
    mv.called.extend(called);
}

/// Report the methods of a `Partial` a spread copies where an object literal's reads `this`
/// ([`StoredRead::partial_of`]).
fn check_copied(cx: &mut Ctx, reads: Vec<StoredRead>) {
    let mut seen = FxHashSet::default();
    for r in reads {
        let Some(of) = r.partial_of else { continue };
        let mut from = cx.converting_to(of);
        from.push(of);
        let slots = &cx.object_impls.method_values.this_slots;
        let reads_this = slots.iter().any(|(d, slot)| {
            from.contains(d)
                && (cx.iface(*d)).is_some_and(|i| i.methods[*slot as usize].name == r.name)
        });
        if reads_this && seen.insert((r.span.file, r.span.lo, r.span.hi)) {
            let (name, iname) = (&r.name, cx.iface_name(of));
            cx.error(
                velt_common::Diagnostic::error(
                    format!("a copy of a `Partial<{iname}>` is not supported yet where the method `{name}` of an object literal uses `this`"),
                    r.span,
                )
                .with_note("Node calls the copied method with the new object as `this`, while Velt keeps the object it was read from")
                .with_note(format!("write `{name}` in that literal without `this`, or give the copy a method of its own")),
            );
        }
    }
}

impl FnCx<'_, '_> {
    /// The member named at `name` is read as a field.
    pub(crate) fn note_field_read(&mut self, name: Span) {
        if !self.cx.scopes[self.module].is_std {
            let reads = &mut self.cx.object_impls.method_values.field_reads;
            reads.entry(name).or_insert(true);
        }
    }

    /// `read` checks the member named at `name`, which counts as a field only where each check of
    /// it notes one: a closure's body may be checked with parameters of other types first.
    pub(crate) fn field_read_or_not<R>(
        &mut self,
        name: Span,
        read: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.cx.scopes[self.module].is_std {
            return read(self);
        }
        let reads = &mut self.cx.object_impls.method_values.field_reads;
        let before = reads.remove(&name);
        let r = read(self);
        let reads = &mut self.cx.object_impls.method_values.field_reads;
        if before == Some(false) || !reads.contains_key(&name) {
            reads.insert(name, false);
        }
        r
    }

    /// Record the properties `names` ([`Self::method_call_names`]) the checked call `h` calls
    /// as methods (`MethodValues::called`), unless `h` calls a class's (or struct's) own
    /// method, directly or through its table: an object literal's property is never one.
    pub(crate) fn note_method_call(&mut self, names: Vec<String>, h: &hir::Expr) {
        if let hir::ExprKind::Call {
            callee: hir::Callee::Def(..) | hir::Callee::Virtual { .. },
            ..
        } = &h.kind
        {
            return;
        }
        if self.cx.makes_unit() {
            for n in names {
                let users = self.cx.unit_sums.called.entry(n).or_default();
                users.note(self.body_def);
            }
            return;
        }
        let called = &mut self.cx.object_impls.method_values.called;
        for n in names {
            if !called.contains(&n) {
                called.insert(n);
            }
        }
    }

    /// The properties a call of `callee` calls as methods, which Node passes the object they
    /// are read from as `this`.
    pub(crate) fn method_call_names(&mut self, callee: &ast::Expr) -> Vec<String> {
        let callee = unwrapped(callee);
        let mut names = vec![];
        match &callee.kind {
            ast::ExprKind::Member { object, prop, .. } => {
                names.push(prop.name.clone());
                // `o.f.call(x)`, `o.f.apply(x, args)`, `o.f.bind(x)`: `f` with another `this`.
                if matches!(prop.name.as_str(), "call" | "apply" | "bind") {
                    names.extend(self.prop_name(unwrapped(object)));
                }
            }
            ast::ExprKind::Index { .. } => names.extend(self.prop_name(callee)),
            _ => {}
        }
        names
    }

    /// A call of `f`, the value of `callee` read with a key that isn't written (`o[k]()`):
    /// unless `f` is an array's or tuple's element, any property may be called as a method.
    pub(crate) fn note_computed_call(&mut self, callee: &ast::Expr, f: &hir::Expr) {
        let ast::ExprKind::Index { index, .. } = &unwrapped(callee).kind else {
            return;
        };
        if matches!(&index.kind, ast::ExprKind::Lit(ast::Lit::Str(_))) {
            return;
        }
        if self.is_element(f) {
            return;
        }
        match self.cx.makes_unit() {
            true => self.cx.unit_sums.called_computed.note(self.body_def),
            false => self.cx.object_impls.method_values.called_computed = true,
        }
    }

    /// `h`, a value read from `object` by the key `index`: when the key isn't written and `h` may
    /// be a function, unless it is an array's or tuple's element, any method may be read as a
    /// value, or an object literal's when `object` is a record.
    pub(crate) fn note_keyed_read(&mut self, object: &ast::Expr, index: &ast::Expr, h: &hir::Expr) {
        if self.cx.object_impls.method_values.read_computed
            || matches!(&index.kind, ast::ExprKind::Lit(_))
            || self.cx.scopes[self.module].is_std
            || !may_hold_fn(self.cx, h.ty)
            || self.is_element(h)
        {
            return;
        }
        // What the read can give goes by its base ([`Keyed`]); one that doesn't say: anything.
        let base = keyed_base(h).or_else(|| self.peek_ty(object));
        let base = base.map(|t| self.cx.ty.opt_payload(t).unwrap_or(t));
        let record = base.is_some_and(|t| self.record_args(t).is_some());
        let class = match base.map(|t| self.cx.ty.kind(t)) {
            Some(TyKind::Adt(d, _)) => self.cx.adt(*d).map(|a| (*d, object_type(a))),
            _ => None,
        };
        let dynamic = base.is_some_and(|t| self.cx.dynamic(t).is_some());
        let mv = &mut self.cx.object_impls.method_values;
        match class {
            _ if record => mv.record_read_computed = true,
            Some((_, true)) => mv.record_read_computed = true,
            Some((d, false)) => {
                mv.read_of.insert(d);
            }
            None if dynamic => mv.read_dynamic = true,
            None => mv.read_computed = true,
        }
    }

    /// Is `h` an array's or tuple's element?
    fn is_element(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            hir::ExprKind::Index { base, .. } => {
                let t = self.cx.ty.opt_payload(base.ty).unwrap_or(base.ty);
                matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
            }
            _ => false,
        }
    }

    /// The property `e` reads when its name is written: `o.f`, `o["f"]`, `o[SYMBOL]`.
    fn prop_name(&mut self, e: &ast::Expr) -> Option<String> {
        match &e.kind {
            ast::ExprKind::Member { prop, .. } => Some(prop.name.clone()),
            ast::ExprKind::Index { index, .. } => match &index.kind {
                ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(s.clone()),
                _ => self.symbol_key_of(index),
            },
            _ => None,
        }
    }
}

/// The type of the value that the keyed read `h` reads from, where `h` says.
fn keyed_base(h: &hir::Expr) -> Option<TyId> {
    match &h.kind {
        hir::ExprKind::Index { base, .. } => Some(base.ty),
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyGet | hir::Intrinsic::AnyIndex),
            args,
        } => args.first().map(|a| a.ty),
        _ => None,
    }
}

/// Is `a` an object type (`{ f(): void }`), whose values are object literals, and no class?
fn object_type(a: &crate::defs::AdtInfo) -> bool {
    use crate::hir::AdtKind;
    a.kind == AdtKind::Anon || (a.kind == AdtKind::Struct && a.decl.get().is_none())
}

/// What the program's reads by a key that isn't written (`o[k]`) may give as a value, by the bases
/// they read from (module docs).
struct Keyed {
    /// Any method: a base said nothing, or any object may be in a dynamic value.
    anything: bool,
    /// An object literal's method.
    literals: bool,
    /// The methods of these classes.
    classes: FxHashSet<DefId>,
    /// The static methods of these: the classes whose object, or that of one below, may be in a dynamic
    /// value.
    statics: FxHashSet<DefId>,
}

impl Keyed {
    fn of(cx: &mut Ctx) -> Keyed {
        let mv = &cx.object_impls.method_values;
        let mut out = Keyed {
            anything: mv.read_computed,
            literals: mv.record_read_computed || mv.read_dynamic,
            classes: FxHashSet::default(),
            statics: FxHashSet::default(),
        };
        if out.anything {
            return out;
        }
        let dynamic = mv.read_dynamic;
        // The order doesn't tell: a set is made of them.
        let bases: Vec<DefId> = mv.read_of.iter().copied().collect();
        for b in bases {
            // A class has its interfaces' own methods too, which have no class.
            out.literals = true;
            line(cx, b, &mut out.classes);
            out.classes.extend(crate::ownership::subclasses_now(cx, b));
        }
        if dynamic {
            // All but those whose object answers for no static member (`crate::static_tables`).
            let without = &cx.objects.static_tables.without;
            for d in own_types(cx) {
                if matches!(cx.info[d.0 as usize], DefInfo::Adt(_)) && !without.contains(&d) {
                    line(cx, d, &mut out.statics);
                }
            }
            match crate::ownership::dynamic_classes(cx) {
                Some(held) => held.into_iter().for_each(|d| line(cx, d, &mut out.classes)),
                None => out.anything = true,
            }
        }
        out
    }

    /// May such a read give method `m`?
    fn gives(&self, m: &Method) -> bool {
        self.anything
            || match m.owner {
                Some(c) if m.is_static => self.statics.contains(&c),
                Some(c) => self.classes.contains(&c),
                None => self.literals,
            }
    }
}

/// Adds `d` and the classes above it, whose members it has too, to `to`.
fn line(cx: &Ctx, d: DefId, to: &mut FxHashSet<DefId>) {
    let mut next = Some(d);
    while let Some(c) = next.filter(|c| to.insert(*c)) {
        next = match &cx.info[c.0 as usize] {
            DefInfo::Adt(a) => a.base.and_then(|b| match cx.ty.kind(b) {
                TyKind::Adt(above, _) => Some(*above),
                _ => None,
            }),
            _ => None,
        };
    }
}

/// The program's types. By units, those of packages in std's unit too, and not std's (reading one
/// decodes it).
fn own_types(cx: &Ctx) -> Vec<DefId> {
    match cx.units_stage {
        crate::units::Stage::App => cx.own_types(),
        _ => (0..cx.info.len() as u32).map(DefId).collect(),
    }
}

/// May a value of type `t` be a function?
fn may_hold_fn(cx: &mut Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    match cx.union_members(t) {
        Some(members) => members.into_iter().any(|m| may_hold_fn(cx, m)),
        None => {
            cx.dynamic(t).is_some()
                || matches!(
                    cx.ty.kind(t),
                    TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_)
                )
        }
    }
}

/// `e` without the wrappers that keep a method call one (`(o.f)()`, `o.f!()`, `(o.f as F)()`).
pub(crate) fn unwrapped(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) => unwrapped(x),
        ast::ExprKind::Cast { expr, .. } => unwrapped(expr),
        _ => e,
    }
}

/// A function signature: parameter and result types.
type Sig = (Vec<TyId>, TyId);

/// A method that may read `this`.
struct Method {
    /// Its class; none: an object literal's or an interface's own.
    owner: Option<DefId>,
    /// It is the class's own (`static`), a member of the class's object.
    is_static: bool,
    /// None: of a generic one.
    takes: Option<Takes>,
}

/// What a method takes and gives.
struct Takes {
    /// The parameters that take one argument each, a rest parameter left out.
    params: Vec<TyId>,
    /// So many of them, from the first, have no default and aren't optional.
    required: usize,
    ret: TyId,
}

impl Takes {
    fn of(params: &[crate::defs::ParamSig], rest: bool, ret: TyId) -> Takes {
        let each = &params[..params.len() - usize::from(rest && !params.is_empty())];
        let needed = each.iter().rposition(|p| p.default.is_none());
        Takes {
            params: each.iter().map(|p| p.ty).collect(),
            required: needed.map_or(0, |i| i + 1),
            ret,
        }
    }
}

/// The methods that may read `this` (module docs).
#[derive(Default)]
struct ThisMethods {
    /// Their names, each with whether an object literal's or an interface's own is among them (not
    /// only classes').
    names: FxHashMap<String, bool>,
    /// The parameter and result types of each that isn't generic, with its name and place, in source
    /// order.
    sigs: Vec<(String, Span, Sig)>,
    /// The getters that may read `this`, with their types: no methods, but what they return may be.
    getters: Vec<(String, TyId)>,
    /// The methods of each name: the class (none: an object literal's or an interface's own), and
    /// the parameter and result types (none: of a generic one).
    by_name: FxHashMap<String, Vec<Method>>,
}

/// The program's [`ThisMethods`]. Any interface's
/// counts, not only the one a value was read from: an adapter fills one interface's slot with
/// another interface's method, and a class's subclasses implement its interfaces' methods too.
fn this_methods(cx: &Ctx) -> ThisMethods {
    let ThisMethods {
        mut names,
        mut sigs,
        mut getters,
        mut by_name,
    } = ThisMethods::default();
    let params = |ps: &[crate::defs::ParamSig]| ps.iter().map(|p| p.ty).collect::<Vec<_>>();
    let of_iface = |m: &crate::defs::IfaceMethod| Method {
        owner: None,
        is_static: false,
        takes: (m.generics.names.is_empty()).then(|| Takes::of(&m.params, m.rest, m.ret)),
    };
    for &(d, slot) in &cx.object_impls.method_values.this_slots {
        if let Some(m) = cx.iface(d).and_then(|i| i.methods.get(slot as usize)) {
            if accessor(&m.name, m.is_getter, m.ret, &mut getters) {
                continue;
            }
            names.insert(m.name.clone(), true);
            let sig = (m.generics.names.is_empty()).then(|| (params(&m.params), m.ret));
            let named = by_name.entry(m.name.clone()).or_default();
            named.push(of_iface(m));
            if let Some(sig) = sig {
                sigs.push((m.name.clone(), m.span, sig));
            }
        }
    }
    // Std's own types don't count (module docs).
    let std = |module: usize| cx.scopes[module].is_std;
    for d in own_types(cx) {
        let k = d.0 as usize;
        match &cx.info[k] {
            DefInfo::Iface(i) if !std(i.module) => {
                for m in &i.methods {
                    if m.default.is_some_and(|d| uses_this(cx, d))
                        && !accessor(&m.name, m.is_getter, m.ret, &mut getters)
                    {
                        names.insert(m.name.clone(), true);
                        let sig = (m.generics.names.is_empty()).then(|| (params(&m.params), m.ret));
                        let named = by_name.entry(m.name.clone()).or_default();
                        named.push(of_iface(m));
                        if let Some(sig) = sig {
                            sigs.push((m.name.clone(), m.span, sig));
                        }
                    }
                }
            }
            DefInfo::Adt(a) if !std(a.module) => {
                for (name, m) in &a.methods {
                    if !uses_this(cx, m.def) {
                        continue;
                    }
                    let f = match &cx.info[m.def.0 as usize] {
                        DefInfo::Fn(f) => Some(f),
                        _ => None,
                    };
                    if f.is_some_and(|f| accessor(name, f.is_getter, f.ret, &mut getters)) {
                        continue;
                    }
                    names.entry(name.clone()).or_insert(false);
                    let plain = f.filter(|f| f.generics.names.is_empty());
                    let sig = plain.map(|f| (params(&f.params), f.ret));
                    let named = by_name.entry(name.clone()).or_default();
                    named.push(Method {
                        owner: Some(d),
                        is_static: m.is_static,
                        takes: plain.map(|f| Takes::of(&f.params, f.rest, f.ret)),
                    });
                    if let (Some(f), Some(sig)) = (plain, sig) {
                        sigs.push((name.clone(), f.span, sig));
                    }
                }
            }
            _ => {}
        }
    }
    // Source order, so the method a message names is the same on every machine.
    sigs.sort_by(|a, b| (a.1.file, a.1.lo, &a.0).cmp(&(b.1.file, b.1.lo, &b.0)));
    ThisMethods {
        names,
        sigs,
        getters,
        by_name,
    }
}

/// May `method`, read as a value, be a function value of the types `value`? Not where the value
/// takes fewer arguments than the method needs, or where a parameter or the result of one is plainly no
/// value of the other's: a number and a string, a list and a function. Anything a type doesn't say at once
/// (a class, an interface, a union, a type parameter, a dynamic type) may be; a result nobody reads
/// (`void`) may be any.
fn may_be_value(cx: &Ctx, method: &Takes, value: &Sig) -> bool {
    let (to, to_ret) = value;
    let unit = |t: TyId| matches!(cx.ty.kind(t), TyKind::Unit);
    method.required <= to.len()
        && (method.params.iter().zip(to)).all(|(a, b)| may_be_same(cx, *a, *b))
        && (unit(*to_ret) || may_be_same(cx, method.ret, *to_ret))
}

/// May a value of type `a` be one of type `b`, going by the kinds of the two alone?
fn may_be_same(cx: &Ctx, a: TyId, b: TyId) -> bool {
    /// The kinds that say at once what a value is; none: it may be of several.
    fn kind(cx: &Ctx, t: TyId) -> Option<u8> {
        if cx.dynamic(t).is_some() {
            return None;
        }
        Some(match cx.ty.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) => 0,
            TyKind::Bool => 1,
            TyKind::Str => 2,
            TyKind::Unit => 3,
            TyKind::Symbol => 4,
            TyKind::Array(_) | TyKind::Tuple(_) => 5,
            TyKind::Map(..) => 6,
            TyKind::Promise(..) => 7,
            TyKind::FnPtr { .. } | TyKind::Closure(_) => 8,
            _ => return None,
        })
    }
    match (kind(cx, a), kind(cx, b)) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// Is the member under the key `name` a getter, noted in `getters` with its type, or a setter
/// (`set name`)?
fn accessor(name: &str, is_getter: bool, ty: TyId, getters: &mut Vec<(String, TyId)>) -> bool {
    if is_getter {
        getters.push((name.to_string(), ty));
    }
    is_getter || name.starts_with("set ")
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    MethodValues {
        this_slots, reads, called, called_computed, read_computed, record_read_computed, read_dynamic,
        read_of, field_reads,
    }
    StoredRead { name, read, span, methods, sig, own, dynamic, plain, partial_of }
}
