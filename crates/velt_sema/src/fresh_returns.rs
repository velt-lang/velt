//! Which call results are fresh (#268): a `C[]` from `mk()` widens to `Named[]` by building a
//! new array (`body::expr::widen_fresh`), which is only what TypeScript does when nothing else
//! references the value. Velt's values are shared like JavaScript's, so `get items() { return
//! this.cs; }` returns the object's own array: converting a copy would make writes through the
//! `Named[]` miss it. The widening is checked when it is made, and its callees here, once every
//! body is checked: a function returns fresh values when each `return` is a literal, `new`, a
//! call of a function that returns fresh values (recursion assumes it does: a greatest fixpoint),
//! or a local initialized and assigned only with such values and otherwise only read, indexed or
//! used as the receiver of a builtin array operation (`out.push(x)`) or of a method that does no
//! more with it (`out[key] = x` of a record), also in a closure that ends with the call it is
//! passed to (`xs.forEach((x) => { out[x] = 1; })`, [`lent`]), never stored or passed on. Anything
//! else is reported at the widening, with the conversion to write instead.

mod lent;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, PatKind, Stmt,
    StmtKind as S, TyId, TyKind, UseMode,
};
use crate::object_copies::Write;
use crate::visit::{self, VisitMut};

/// A widened call result, valid if every function in `callees` returns fresh values.
#[derive(Clone)]
pub(crate) struct FreshCheck {
    pub callees: Vec<DefId>,
    pub span: Span,
    pub from: TyId,
    pub to: TyId,
}

/// The functions a value's freshness depends on, if it is fresh when they return fresh values:
/// a literal, `new` or a builtin copy (none), a direct call (its callee), `await` of one.
pub(crate) fn fresh_callees(h: &Expr) -> Option<Vec<DefId>> {
    match &h.kind {
        E::Call { callee, .. } => match callee {
            Callee::Def(d, _) => Some(vec![*d]),
            Callee::Intrinsic(i) => fresh_intrinsic(*i).then(Vec::new),
            _ => None,
        },
        // A new object is fresh when its constructor keeps `this` to itself (`ctor_fresh`).
        E::New { def, .. } => Some(vec![*def]),
        E::ArrayLit(_) | E::ConstArray(_) | E::AdtLit { .. } | E::Tuple(_) => Some(vec![]),
        E::Await(x) => fresh_callees(x),
        // A conversion keeps the value: a new one converted to an interface or `any` is new.
        E::ToDyn { expr: x, .. } | E::Upcast(x) => fresh_callees(x),
        E::Block(b) => b.value.as_deref().and_then(fresh_callees),
        _ => None,
    }
}

/// [`fresh_callees`] of a value of the program, where a builtin gives back what it is given
/// (`xs.reduce((r, x) => …, {})`): what makes that.
pub(crate) fn result_callees(cx: &Ctx, h: &Expr) -> Option<Vec<DefId>> {
    let Some((f, init)) = lent::folded(cx, h) else {
        return fresh_callees(h);
    };
    match filled_record(cx, init).map_or_else(|| fresh_callees(init), fresh_callees) {
        Some(mut ds) => {
            ds.push(f);
            Some(ds)
        }
        None => fresh_callees(h),
    }
}

/// Is `h` a value nothing else references yet: a literal, `new`, a builtin copy, or a call of a
/// function that returns fresh values (`slice()`, `map`, `concat`)? Only the value itself is
/// new: what it holds may be shared.
pub(crate) fn fresh_value(cx: &Ctx, h: &Expr) -> bool {
    if let Some(init) = filled_record(cx, h) {
        return fresh_value(cx, init);
    }
    let Some(cs) = fresh_callees(h) else {
        return false;
    };
    let fresh = fresh_functions(cx, cs.iter().copied());
    cs.iter().all(|c| fresh.contains(c))
}

/// A record the compiler builds and fills in a block (an object spread into a `Record`, the
/// rest of a record pattern, `body::object_rest`): `{ let t = new Record(); t[recordExtend](x);
/// t[recordDelete]("k"); t }`, where `t` is only the receiver of std's record methods that
/// copy entries in or delete them, none of which keeps the record or its argument. Its value is
/// new when `t`'s initializer is: that initializer.
fn filled_record<'e>(cx: &Ctx, h: &'e Expr) -> Option<&'e Expr> {
    let E::Block(b) = &h.kind else {
        return None;
    };
    let E::Local(t, _) = b.value.as_deref()?.kind else {
        return None;
    };
    let (first, rest) = b.stmts.split_first()?;
    let S::Let {
        local,
        init: Some(init),
    } = &first.kind
    else {
        return None;
    };
    if *local != t {
        return None;
    }
    let names_t = |e: &Expr| {
        let mut found = false;
        crate::visit_ref::exprs_in(e, &mut |x: &Expr| {
            found |= matches!(x.kind, E::Local(l, _) if l == t);
        });
        found
    };
    let fills = rest.iter().all(|s| match &s.kind {
        S::Expr(Expr {
            kind:
                E::Call {
                    callee: Callee::Def(d, _),
                    args,
                },
            ..
        }) => {
            record_fill(cx, *d)
                && args
                    .first()
                    .is_some_and(|a| matches!(a.kind, E::Local(l, _) if l == t))
                && !args[1..].iter().any(names_t)
        }
        _ => false,
    });
    fills.then_some(init)
}

/// std's `Record` methods that fill a record in ([`record_fill`]), among the program's functions.
pub(crate) fn record_fills(cx: &mut Ctx) -> FxHashSet<DefId> {
    // Of std's unit, the code the program has: reading the rest decodes all of it.
    crate::body::lazy_std::prepare_walk(cx);
    (crate::body::lazy_std::walked(cx, cx.defs.len()).into_iter())
        .map(|i| DefId(i as u32))
        .filter(|&d| matches!(cx.defs[d.0 as usize], Some(Def::Fn(_))) && record_fill(cx, d))
        .collect()
}

/// Is `d` one of std's `Record` methods that copy entries into the record or delete some, and
/// keep neither the record nor what they are given?
fn record_fill(cx: &Ctx, d: DefId) -> bool {
    matches!(
        lent::record_method(cx, d),
        Some(
            "recordExtend"
                | "recordExtendMaybe"
                | "recordDelete"
                | "recordDeleteFresh"
                | "recordDeleteKeyed"
                | "recordDeleteSym"
                | "recordTakeFresh"
        )
    )
}

/// Is the function named `name` what `{ ...r }` of one record calls? It gives back a new record, or
/// the one it was given where no other reference reaches that.
fn is_record_spread(name: &str) -> bool {
    name == velt_common::std_hook!(record_from_spread)
        || name == velt_common::std_hook!(record_from_spread_defined)
}

/// Builtins whose result is a new value.
fn fresh_intrinsic(i: Intrinsic) -> bool {
    matches!(
        i,
        Intrinsic::ArrayWithCapacity | Intrinsic::ArrayZeroed | Intrinsic::Clone
    )
}

/// Report the widened call results whose callees may return a value something else references.
pub(crate) fn check(cx: &mut Ctx) {
    let mut checks = std::mem::take(&mut cx.fresh_checks);
    checks.append(&mut cx.object_impls.fresh_checks);
    if checks.is_empty() {
        return;
    }
    let fresh = fresh_functions(cx, checks.iter().flat_map(|c| c.callees.iter().copied()));
    for c in checks {
        if let Some(d) = c.callees.iter().find(|d| !fresh.contains(d)) {
            report(cx, *d, &c);
        }
    }
}

/// Is `t` a `Record<K, V>`?
fn is_record(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.prelude_adt("Record") == Some(*d))
}

fn report(cx: &mut Ctx, d: DefId, c: &FreshCheck) {
    if let Some(e) = crate::collect::c_sig::ptr_conversion(cx, c.from, c.to, c.span) {
        cx.error(e);
        return;
    }
    let name = match cx.adt(d) {
        Some(a) => format!("new {}", a.name),
        None => cx.fn_info(d).name.clone(),
    };
    let name = name.rsplit("::").next().unwrap_or(&name).to_string();
    let (from, to) = (cx.display(c.from), cx.display(c.to));
    let fix = match cx.ty.array_elem(c.to) {
        Some(_) if matches!(cx.ty.kind(c.from), TyKind::Tuple(_)) => {
            format!("convert a copy instead: `[...(…)]` (a new `{to}`)")
        }
        Some(el) => format!(
            "convert a copy instead: `(…).map((x): {} => x)` (a new `{to}`)",
            cx.display(el)
        ),
        None if matches!(cx.ty.kind(c.to), TyKind::Tuple(_)) => {
            format!("create a new `{to}` from its elements instead")
        }
        None if is_record(cx, c.to) => format!("copy it instead: `{{ ...(…) }}` (a new `{to}`)"),
        None => format!("create a new `{to}` from its fields instead"),
    };
    cx.error(
        Diagnostic::error(
            format!("cannot use the `{from}` that `{name}` returns as `{to}`"),
            c.span,
        )
        .with_note(format!(
            "TypeScript allows this, but `{name}` may return a value that other code still references as `{from}` (a field, a parameter, a stored value); Velt would convert a copy, so writes through the `{to}` would not reach it"
        ))
        .with_note(fix),
    );
}

/// The functions among `roots` (and the functions their results depend on) that return fresh
/// values: start from those whose own `return`s qualify, then drop any that depends on one that
/// does not, until nothing changes.
pub(crate) fn fresh_functions(cx: &Ctx, roots: impl Iterator<Item = DefId>) -> FxHashSet<DefId> {
    let mut deps: FxHashMap<DefId, Option<Vec<DefId>>> = FxHashMap::default();
    let mut work: Vec<DefId> = roots.collect();
    while let Some(d) = work.pop() {
        if deps.contains_key(&d) {
            continue;
        }
        // A program's override may give any value, one it keeps too.
        let own = match crate::ownership::by_program::may_override(cx, d) {
            true => None,
            false => own_fresh(cx, d),
        };
        if let Some(ds) = &own {
            work.extend(ds.iter().copied());
        }
        deps.insert(d, own);
    }
    let mut fresh: FxHashSet<DefId> = deps
        .iter()
        .filter(|(_, v)| v.is_some())
        .map(|(d, _)| *d)
        .collect();
    loop {
        let dropped: Vec<DefId> = fresh
            .iter()
            .copied()
            .filter(|d| {
                let ds = deps[d].as_deref().unwrap_or_default();
                ds.iter().any(|x| !fresh.contains(x))
            })
            .collect();
        if dropped.is_empty() {
            return fresh;
        }
        for d in dropped {
            fresh.remove(&d);
        }
    }
}

/// What a keyed write writes through (`Write::holder`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Holder {
    /// A local of the function (not a closure's capture).
    Local(DefId, LocalId),
    /// A module-level `const` (or `static readonly` field).
    Global(DefId),
}

/// `writes` without the writes through a record view whose holder holds no view
/// ([`fresh_record_holder`]): they reach no object but the record.
pub(crate) fn reaching_writes(cx: &Ctx, writes: Vec<Write>) -> Vec<Write> {
    let mut fresh = FxHashMap::default();
    (writes.into_iter())
        .filter(|w| {
            let Some(at) = w.holder.filter(|_| w.view) else {
                return true;
            };
            !*(fresh.entry(at)).or_insert_with(|| fresh_record_holder(cx, at))
        })
        .collect()
}

/// Does `h` hold only records nothing else references: is every value it is initialized or
/// assigned with a fresh one (`fresh_value`: `{}`, a call returning a new record) or `null`? Such
/// a holder is never a view of another object (`Write::holder`), whatever else the program does
/// with it. A module constant's one initializer; a local's initializer and assignments in its
/// function. A module-level `let`, a parameter, a closure's capture and a local a closure
/// captures (which that closure may assign) are not.
pub(crate) fn fresh_record_holder(cx: &Ctx, h: Holder) -> bool {
    let (d, l) = match h {
        Holder::Local(d, l) => (d, l),
        Holder::Global(d) => return fresh_const(cx, d),
    };
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return false;
    };
    if f.params.iter().any(|p| p.local == l) || f.captures.iter().any(|c| c.inner == l) {
        return false;
    }
    let mut body = f.body.block.clone();
    let mut uses = Uses::default();
    visit::block(&mut body, &mut uses);
    if captured(cx, l, &uses) {
        return false;
    }
    let Some(inits) = uses.inits.get(&l) else {
        return false;
    };
    inits.iter().all(|e| fresh_or_null(cx, e))
}

/// Is module constant `d` initialized with a record nothing else references (`fresh_or_null`)?
fn fresh_const(cx: &Ctx, d: DefId) -> bool {
    cx.global(d).is_some_and(|g| {
        !g.mutable && g.c_global.is_none() && g.init.as_ref().is_some_and(|e| fresh_or_null(cx, e))
    })
}

/// Is `e` `null`, a fresh value (`fresh_value`), maybe made optional, or a module constant of one
/// (`fresh_const`: a compound assignment `cache[k] ||= v` reads it into a local first)?
fn fresh_or_null(cx: &Ctx, e: &Expr) -> bool {
    match &e.kind {
        E::Lit(crate::hir::Lit::Null) => true,
        E::WrapSome(x) => fresh_or_null(cx, x),
        E::Global(d) => fresh_const(cx, *d),
        _ => fresh_value(cx, e),
    }
}

/// `Some(callees)` when every value function `d` returns is fresh provided `callees` return
/// fresh values.
fn own_fresh(cx: &Ctx, d: DefId) -> Option<Vec<DefId>> {
    if cx.adt(d).is_some() {
        return ctor_fresh(cx, d);
    }
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return crate::std_known::gives_new(cx, d).then(Vec::new);
    };
    if f.is_generator {
        return None;
    }
    if is_record_spread(&f.name) {
        return Some(vec![]);
    }
    let mut body = f.body.block.clone();
    let mut uses = Uses::default();
    visit::block(&mut body, &mut uses);
    if let Some(v) = &body.value {
        uses.returns.push((**v).clone());
    }
    let mut r = Returns {
        cx,
        callees: vec![],
        returned: FxHashMap::default(),
    };
    let returns = std::mem::take(&mut uses.returns);
    if !returns.iter().all(|e| r.expr(e, true)) {
        return None;
    }
    let mut params: FxHashSet<LocalId> = f.params.iter().map(|p| p.local).collect();
    // `reduce`'s function (`lent::folded`): what it is given is `init`, or what it returned.
    if cx.fn_info(d).kind == crate::defs::FnKind::Closure {
        if let Some(acc) = f.params.get(f.captures.len()) {
            params.remove(&acc.local);
            uses.inits.entry(acc.local).or_default();
        }
    }
    // (Looking at what one holds may add the temporary of a literal it was initialized with.)
    let mut seen = FxHashSet::default();
    while let Some(l) = (r.returned.keys().copied()).find(|l| !seen.contains(l)) {
        seen.insert(l);
        if !fresh_local(cx, l, &params, &uses, &mut r) {
            return None;
        }
    }
    Some(r.callees)
}

/// Local `l`, returned `r.returned[l]` times, holds only fresh values nothing else references.
fn fresh_local(
    cx: &Ctx,
    l: LocalId,
    params: &FxHashSet<LocalId>,
    uses: &Uses,
    r: &mut Returns<'_, '_>,
) -> bool {
    if params.contains(&l) {
        return false;
    }
    let Some(inits) = uses.inits.get(&l) else {
        return false;
    };
    if lent::other_uses(cx, l, uses, 0) != Some(r.returned[&l]) {
        return false;
    }
    inits.iter().all(|e| r.expr(e, false))
}

/// Does a closure created in the body capture `l`?
fn captured(cx: &Ctx, l: LocalId, uses: &Uses) -> bool {
    uses.closures
        .iter()
        .any(|c| match cx.defs.get(c.0 as usize) {
            Some(Some(Def::Fn(cf))) => cf.captures.iter().any(|cap| cap.outer == l),
            _ => true,
        })
}

/// `Some(base classes)` when `new` of class `d` gives an object nothing else references,
/// provided the base classes' constructors do too: its constructor uses `this` only as the base
/// of field reads and writes, and as the receiver of `super(...)` (field initializers cannot use
/// `this`). Passing `this` on, storing it or capturing it lets it escape (`all.push(this)`). A call
/// of one of its own methods on `this` (`this.put(…)`) is allowed when every method the call may
/// run uses its `this` the same way ([`keeps_this`], #2893).
fn ctor_fresh(cx: &Ctx, d: DefId) -> Option<Vec<DefId>> {
    let Some(ctor) = cx.adt(d)?.ctor else {
        return Some(vec![]);
    };
    let Some(Some(Def::Fn(f))) = cx.defs.get(ctor.0 as usize) else {
        return crate::std_known::gives_new(cx, ctor).then(Vec::new);
    };
    let this = f
        .params
        .first()
        .map(|p| p.local)
        .filter(|_| f.self_ty.is_some())?;
    let mut body = f.body.block.clone();
    let (ok, bases, methods) = this_uses(cx, this, &mut body, d);
    let mut memo = FxHashMap::default();
    (ok && methods.iter().all(|&m| keeps_this(cx, m, &mut memo))).then_some(bases)
}

/// How `body` uses its `this` (local `this`, of class `class`): whether only as the base of field
/// reads and writes, the receiver of `super(...)` and of method calls; the classes whose
/// constructors `super(...)` runs, and every method a call on `this` may run.
fn this_uses(
    cx: &Ctx,
    this: LocalId,
    body: &mut Block,
    class: DefId,
) -> (bool, Vec<DefId>, Vec<DefId>) {
    let mut w = ThisUses {
        cx,
        this,
        class,
        total: 0,
        allowed: 0,
        bases: vec![],
        closures: vec![],
        methods: vec![],
    };
    visit::block(body, &mut w);
    let uses = Uses {
        closures: std::mem::take(&mut w.closures),
        ..Uses::default()
    };
    let ok = w.total == w.allowed && !captured(cx, this, &uses);
    (ok, w.bases, w.methods)
}

/// Does method `m` keep its `this` to itself, as [`ctor_fresh`] requires of a constructor: used
/// only as a field base and the receiver of methods that keep it too, never stored, returned,
/// passed on or captured? A method being decided counts as keeping it (a cycle adds no escape).
fn keeps_this(cx: &Ctx, m: DefId, memo: &mut FxHashMap<DefId, bool>) -> bool {
    if let Some(&b) = memo.get(&m) {
        return b;
    }
    memo.insert(m, true);
    let b = (|| {
        let Some(Some(Def::Fn(f))) = cx.defs.get(m.0 as usize) else {
            return crate::std_known::keeps_this(cx, m);
        };
        if f.is_generator || f.is_async {
            return false;
        }
        let Some(TyKind::Adt(class, _)) = f.self_ty.map(|t| cx.ty.kind(t)) else {
            return false;
        };
        let Some(this) = f.params.first().map(|p| p.local) else {
            return false;
        };
        let mut body = f.body.block.clone();
        let (ok, _, methods) = this_uses(cx, this, &mut body, *class);
        ok && methods.iter().all(|&x| keeps_this(cx, x, memo))
    })();
    memo.insert(m, b);
    b
}

/// [`keeps_this`] of one method.
pub(crate) fn method_keeps_this(cx: &Ctx, m: DefId) -> bool {
    keeps_this(cx, m, &mut FxHashMap::default())
}

/// The methods a call of slot `slot` on a `class` object may run: the class's own and every
/// subclass's override.
pub(crate) fn slot_methods(cx: &Ctx, class: DefId, slot: u32) -> Vec<DefId> {
    let extends = |i: usize| {
        let mut c = DefId(i as u32);
        for _ in 0..64 {
            if c == class {
                return true;
            }
            let Some(base) = cx.adt(c).and_then(|a| a.base) else {
                return false;
            };
            let TyKind::Adt(b, _) = cx.ty.kind(base) else {
                return false;
            };
            c = *b;
        }
        false
    };
    let mut seen = FxHashSet::default();
    let mut out = vec![];
    // Only the classes (`Adt` entries): nothing else extends `class`.
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        if !extends(i) {
            continue;
        }
        if let Some(&m) = cx
            .vtable_of(DefId(i as u32))
            .and_then(|v| v.get(slot as usize))
        {
            if seen.insert(m) {
                out.push(m);
            }
        }
    }
    out
}

/// How a constructor body uses its `this` (`ctor_fresh`).
struct ThisUses<'c, 'm> {
    cx: &'c Ctx<'m>,
    this: LocalId,
    /// The class `this` is (its methods' overrides are what a call on it may run).
    class: DefId,
    /// Every method a call on `this` may run (each must keep `this` too: [`keeps_this`]).
    methods: Vec<DefId>,
    total: u32,
    allowed: u32,
    /// Classes whose constructors `super(...)` runs on `this`.
    bases: Vec<DefId>,
    closures: Vec<DefId>,
}

impl ThisUses<'_, '_> {
    fn is_this(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => *l == self.this,
            E::Upcast(x) => self.is_this(x),
            _ => false,
        }
    }
}

impl VisitMut for ThisUses<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Local(l, _) if *l == self.this => self.total += 1,
            E::Closure(c) => self.closures.push(*c),
            E::Field { base, .. } if self.is_this(base) => self.allowed += 1,
            E::Call {
                callee: Callee::Def(c, _),
                args,
            } if args.first().is_some_and(|a| self.is_this(a))
                && self.cx.fn_info(*c).kind == crate::defs::FnKind::Ctor =>
            {
                if let Some(owner) = self.cx.fn_info(*c).owner {
                    self.allowed += 1;
                    self.bases.push(owner);
                }
            }
            // A method called on `this` (`this.put(…)`): allowed here, provided every method it
            // may run keeps `this` too (`ctor_fresh`). Its other arguments count as usual.
            E::Call {
                callee: Callee::Def(c, _),
                args,
            } if args.first().is_some_and(|a| self.is_this(a))
                && self.cx.fn_info(*c).kind == crate::defs::FnKind::Method =>
            {
                self.allowed += 1;
                self.methods.push(*c);
            }
            E::Call {
                callee: Callee::Virtual { slot },
                args,
            } if args.first().is_some_and(|a| self.is_this(a)) => {
                self.allowed += 1;
                let ms = slot_methods(self.cx, self.class, *slot);
                if ms.is_empty() {
                    // Not resolved: `this` escapes as far as this check knows.
                    self.allowed -= 1;
                }
                self.methods.extend(ms);
            }
            _ => {}
        }
    }
}

/// The returned values of one function, checked for freshness.
struct Returns<'c, 'm> {
    cx: &'c Ctx<'m>,
    /// Functions whose results are returned.
    callees: Vec<DefId>,
    /// How often each local is returned.
    returned: FxHashMap<LocalId, u32>,
}

impl Returns<'_, '_> {
    /// Is `e` fresh (a returned local only provisionally, see `fresh_local`)? A local is fresh
    /// only where it is returned (`ret`), not where it initializes another.
    fn expr(&mut self, e: &Expr, ret: bool) -> bool {
        match &e.kind {
            E::Local(l, _) if ret => {
                *self.returned.entry(*l).or_insert(0) += 1;
                true
            }
            // A closure returns its parameter, which it borrows, as a share of it.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if matches!(
                args[..],
                [Expr {
                    kind: E::Local(..),
                    ..
                }]
            ) =>
            {
                self.expr(&args[0], ret)
            }
            E::If { then, els, .. } => self.expr(then, ret) && self.expr(els, ret),
            E::Match { arms, .. } => arms.iter().all(|a| self.expr(&a.body, ret)),
            // A record literal is a block that fills a temporary and gives it: a value of its own
            // wherever the block stands.
            E::Block(b) => b.value.as_deref().is_some_and(|v| {
                let own = matches!(v.kind, E::Local(l, _) if b.stmts.iter().any(
                    |s| matches!(s.kind, S::Let { local, .. } if local == l)
                ));
                self.expr(v, ret || own)
            }),
            E::Await(x) => self.expr(x, ret),
            _ if let Some((f, init)) = lent::folded(self.cx, e) => {
                self.callees.push(f);
                self.expr(init, false)
            }
            _ => match fresh_callees(e) {
                Some(ds) => {
                    self.callees.extend(ds);
                    true
                }
                None => false,
            },
        }
    }
}

/// How the locals of a body are used.
#[derive(Default)]
struct Uses {
    /// `return` values.
    returns: Vec<Expr>,
    /// Every value a local is initialized or assigned with.
    inits: FxHashMap<LocalId, Vec<Expr>>,
    /// Occurrences of each local.
    total: FxHashMap<LocalId, u32>,
    /// Occurrences that neither store nor pass on its value: read through (`xs.length`,
    /// `xs[i]`, a field), the receiver of a builtin (`xs.push(x)`), assigned to.
    allowed: FxHashMap<LocalId, u32>,
    /// Functions each local is given to first, which use up an occurrence if they keep it to
    /// themselves ([`keeps_this`], `lent::only_reads_record`).
    methods: FxHashMap<LocalId, Vec<DefId>>,
    /// Functions of two parameters given each local second (the hook of `k in r`).
    second: FxHashMap<LocalId, Vec<DefId>>,
    /// Locals initialized with each local, or bound to it.
    names: FxHashMap<LocalId, Vec<LocalId>>,
    /// Closures created in the body.
    closures: Vec<DefId>,
    /// Closures passed where they are written: to which function, as which argument.
    given: Vec<(DefId, DefId, usize)>,
}

impl Uses {
    fn allow(&mut self, e: &Expr) {
        if let E::Local(l, m) = &e.kind {
            if matches!(m, UseMode::Borrow | UseMode::BorrowMut | UseMode::Copy) {
                *self.allowed.entry(*l).or_insert(0) += 1;
            }
        }
    }
}

impl VisitMut for Uses {
    fn stmt(&mut self, s: &mut Stmt) {
        match &s.kind {
            S::Return(Some(e)) => self.returns.push(e.clone()),
            S::Let {
                local,
                init: Some(e),
            } => {
                if let E::Local(l, UseMode::Borrow) = e.kind {
                    self.names.entry(l).or_default().push(*local);
                }
                self.inits.entry(*local).or_default().push(e.clone());
            }
            S::Let { local, init: None } => {
                self.inits.entry(*local).or_default();
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Local(l, _) => *self.total.entry(*l).or_insert(0) += 1,
            E::Closure(c) => self.closures.push(*c),
            E::Field { base, .. } | E::Index { base, .. } => self.allow(base),
            // The temporary of `k in l`.
            E::Match { scrutinee, arms } => {
                if let (E::Local(l, UseMode::Borrow), [arm]) = (&scrutinee.kind, &arms[..]) {
                    if let PatKind::Binding(n, _) = arm.pat.kind {
                        self.names.entry(*l).or_default().push(n);
                    }
                }
            }
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } if !matches!(i, Intrinsic::Share | Intrinsic::Transfer) => {
                if let Some(a) = args.first() {
                    self.allow(a);
                }
            }
            E::Call {
                callee: Callee::Def(m, _),
                args,
            } => {
                if let Some(E::Local(l, _)) = args.first().map(|a| &a.kind) {
                    self.methods.entry(*l).or_default().push(*m);
                }
                if let [_, a] = &args[..] {
                    if let E::Local(l, _) = a.kind {
                        self.second.entry(l).or_default().push(*m);
                    }
                }
                for (k, a) in args.iter().enumerate() {
                    if let E::Closure(c) = a.kind {
                        self.given.push((c, *m, k));
                    }
                }
            }
            E::Assign { place, value } => {
                if let E::Local(l, _) = place.kind {
                    *self.allowed.entry(l).or_insert(0) += 1;
                    self.inits.entry(l).or_default().push((**value).clone());
                }
            }
            _ => {}
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    FreshCheck {
        callees, span, from, to,
    }
}
