//! A method a constructor calls on `this` that reads a field the constructor has not assigned
//! yet (#4082). JavaScript reads `undefined` there, and a member of it, or a call of it, throws a
//! `TypeError`. The program compiles, as tsc accepts it; where the field's type has no empty
//! value (a class instance, a `Map`, a function) its slot holds nothing, so such a read stops the
//! program with that `TypeError`'s text instead (the owner's decision). A number, string, array or
//! nullable field reads its zero, as the classes docs describe.
//!
//! While checking a constructor (body/ctor.rs), each call on `this` is recorded with the own
//! fields without a default that are not assigned on every path to it. Once every body is
//! checked, the reads each method makes through `this` of fields it hasn't assigned itself are
//! collected, following the methods it calls on `this` in turn (a virtual call: every override of
//! the slot in the class and its subclasses). A read is tested when the field is:
//!
//! - one of the constructor's class's fields not assigned at the call; or
//! - a field a subclass declares, read by an override in that subclass (when the constructor
//!   runs as the subclass's `super(...)`, the subclass's fields, initialized ones too, are set
//!   only after it returns, as in JavaScript).
//!
//! The test (`Intrinsic::FieldUnset`, the slot's first word is zero) is put before those reads
//! only, in the methods that make them (`guard_reads`): no other code changes. Its message is
//! Node's for how the read is used: `Cannot read properties of undefined (reading 'v')` for a
//! member, `this.f is not a function` for a call, and one naming the field otherwise (a getter
//! returning it). A method that hands `this` to anything else (a function, a closure, a field)
//! is followed no further.

mod flow;

pub(crate) use flow::{meet, ReadFlow};
use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{self, Callee, Def, DefId, Expr, ExprKind as E, LocalId, StmtKind as SK};

/// What a call on `this` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A method called directly.
    Method(DefId),
    /// A virtual call of the receiver class's slot.
    Slot(u32),
    /// Constructor `def` itself (no call): the closures it creates (`guard_closures`).
    Ctor(DefId),
}

/// A call on `this` in the constructor of `class`, with the own fields (their indexes) not
/// assigned on every path to it.
#[derive(Clone, Debug)]
pub(crate) struct ThisCall {
    pub class: DefId,
    pub target: Target,
    pub unassigned: Vec<u32>,
    /// For [`Target::Ctor`]: `this` escapes the constructor's straight-line code somewhere,
    /// while every subclass's own fields are unassigned (it runs as their `super(...)`).
    pub escapes: bool,
}

/// The call `x` makes on the local `this`, if it is one.
pub(crate) fn this_call(x: &Expr, this: LocalId) -> Option<Target> {
    let E::Call { callee, args } = &x.kind else {
        return None;
    };
    if !args.first().is_some_and(|a| is_this(a, this)) {
        return None;
    }
    match callee {
        Callee::Def(d, _) => Some(Target::Method(*d)),
        Callee::Virtual { slot } => Some(Target::Slot(*slot)),
        _ => None,
    }
}

fn is_this(e: &Expr, this: LocalId) -> bool {
    match &e.kind {
        E::Local(l, _) => *l == this,
        E::Upcast(x) => is_this(x, this),
        _ => false,
    }
}

/// Reports the calls of [`ThisCall`] whose methods read what isn't set yet (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    let calls = std::mem::take(&mut cx.ctor_this_calls);
    if calls.is_empty() {
        return;
    }
    let mut reads = Reads::default();
    // The reads to test, by method: the span of each `this.f` and the field's index.
    let mut guards: FxHashMap<DefId, Vec<(Span, u32)>> = FxHashMap::default();
    // Fields `this` escaped before they were assigned, by class, and the constructors.
    let mut escaped: Vec<(DefId, Vec<u32>)> = vec![];
    let mut ctors: Vec<DefId> = vec![];
    for call in calls {
        if let Target::Ctor(def) = call.target {
            guard_closures(cx, call.class, def, &mut guards);
            ctors.push(def);
            let fields: Vec<u32> = (call.unassigned.iter().copied())
                .filter(|&f| holds_no_value(cx, call.class, f))
                .collect();
            if !fields.is_empty() {
                escaped.push((call.class, fields));
            }
            if call.escapes {
                escaped.extend(subclass_fields(cx, call.class));
            }
            continue;
        }
        let methods = methods_of(cx, call.class, call.target);
        for r in reads.of(cx, &methods) {
            let (owner, f) = r.field;
            // The constructor's own field not assigned yet, or a subclass's field read by its
            // override while this constructor runs as its `super(...)`.
            let unset = match owner == call.class {
                true => call.unassigned.contains(&f),
                false => is_subclass(cx, owner, call.class),
            };
            if unset && holds_no_value(cx, owner, f) {
                let at = guards.entry(r.method).or_default();
                if !at.contains(&(r.span, f)) {
                    at.push((r.span, f));
                }
            }
        }
    }
    if !escaped.is_empty() {
        guard_escaped(cx, &escaped, &ctors, &mut guards);
    }
    for (m, sites) in guards {
        guard_reads(cx, m, &sites);
    }
}

/// The reads, in every function but the constructors, of a field `this` escaped before it was
/// assigned (`escaped`: class and fields), on a value of that class or a subclass: the code
/// `this` reached may run any of them before the field holds a value (no call graph is
/// followed). Assignments to the field are not reads.
fn guard_escaped(
    cx: &Ctx,
    escaped: &[(DefId, Vec<u32>)],
    ctors: &[DefId],
    guards: &mut FxHashMap<DefId, Vec<(Span, u32)>>,
) {
    let mut by_class: FxHashMap<DefId, Vec<u32>> = FxHashMap::default();
    for (class, fields) in escaped {
        by_class.entry(*class).or_default().extend(fields);
    }
    let ctors: FxHashSet<DefId> = ctors.iter().copied().collect();
    // Is field `f` of a `c` value escaped: on `c` or one of its base classes.
    let hit = |c: DefId, f: u32| {
        let mut cur = Some(c);
        for _ in 0..64 {
            let Some(k) = cur else { return false };
            if by_class.get(&k).is_some_and(|fs| fs.contains(&f)) {
                return true;
            }
            cur = (cx.adt(k).and_then(|a| a.base)).and_then(|b| cx.class_of(b).map(|(b, _)| b));
        }
        false
    };
    for (i, d) in cx.defs.iter().enumerate() {
        let def = DefId(i as u32);
        let Some(Def::Fn(f)) = d else { continue };
        if ctors.contains(&def) {
            continue;
        }
        let mut targets: Option<FxHashSet<Span>> = None;
        let mut at: Vec<(Span, u32)> = vec![];
        crate::visit_ref::exprs(&f.body.block, &mut |x| {
            let E::Field { base, index, .. } = &x.kind else {
                return;
            };
            let Some((c, _)) = cx.class_of(base.ty) else {
                return;
            };
            if !hit(c, *index) {
                return;
            }
            let targets = targets.get_or_insert_with(|| assign_targets(&f.body.block));
            if !targets.contains(&x.span) {
                at.push((x.span, *index));
            }
        });
        if !at.is_empty() {
            let into = guards.entry(def).or_default();
            for s in at {
                if !into.contains(&s) {
                    into.push(s);
                }
            }
        }
    }
}

/// The spans of the places body `b` assigns (not reads of them).
fn assign_targets(b: &hir::Block) -> FxHashSet<Span> {
    let mut targets = FxHashSet::default();
    crate::visit_ref::exprs(b, &mut |x| {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &x.kind {
            targets.insert(place.span);
        }
    });
    targets
}

/// The closures constructor `def` of `class` creates, nested ones too: each read of a field of
/// a `class` value there (through `this` or any other reference to it) that holds no value
/// before it is assigned (an own field without a default; `holds_no_value`) is tested, as a
/// method's is, since such a closure may run before the field is assigned. Assignments to the
/// field are not reads.
fn guard_closures(
    cx: &Ctx,
    class: DefId,
    def: DefId,
    guards: &mut FxHashMap<DefId, Vec<(Span, u32)>>,
) {
    let Some(a) = cx.adt(class) else {
        return;
    };
    let own: Vec<u32> = (a.own_fields_start..a.fields.len())
        .filter(|&i| !a.fields[i].has_default)
        .map(|i| i as u32)
        .collect();
    let fields: Vec<u32> = own
        .into_iter()
        .filter(|&i| holds_no_value(cx, class, i))
        .collect();
    if fields.is_empty() {
        return;
    }
    let mut todo = closures_in(cx, def);
    let mut seen = FxHashSet::default();
    while let Some(c) = todo.pop() {
        if !seen.insert(c) {
            continue;
        }
        todo.extend(closures_in(cx, c));
        let Some(Some(Def::Fn(f))) = cx.defs.get(c.0 as usize) else {
            continue;
        };
        let targets = assign_targets(&f.body.block);
        let mut sites = vec![];
        crate::visit_ref::exprs(&f.body.block, &mut |x| {
            if let E::Field { base, index, .. } = &x.kind {
                let ours = cx.class_of(base.ty).is_some_and(|(d, _)| d == class);
                if ours && fields.contains(index) && !targets.contains(&x.span) {
                    sites.push((x.span, *index));
                }
            }
        });
        let at = guards.entry(c).or_default();
        for site in sites {
            if !at.contains(&site) {
                at.push(site);
            }
        }
    }
}

/// The closures function `d`'s body creates.
fn closures_in(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return vec![];
    };
    let mut out = vec![];
    crate::visit_ref::exprs(&f.body.block, &mut |x| {
        if let E::Closure(c) = &x.kind {
            out.push(*c);
        }
    });
    out
}

/// Each read of `sites` (a `this.f` by span and field index) in method `m`'s body, tested
/// first: a field that holds no value yet stops the program with JavaScript's `TypeError` for
/// how the read is used (module docs). Nothing else changes.
fn guard_reads(cx: &mut Ctx, m: DefId, sites: &[(Span, u32)]) {
    let Some(Some(Def::Fn(f))) = cx.defs.get(m.0 as usize) else {
        return;
    };
    let messages = read_messages(cx, &f.body.block, sites);
    let (bool_, never, str_) = (cx.ty.bool_, cx.ty.never, cx.ty.str_);
    let Some(Some(Def::Fn(f))) = cx.defs.get_mut(m.0 as usize) else {
        return;
    };
    let mut g = Guard {
        left: sites.to_vec(),
        messages,
        types: (bool_, never, str_),
    };
    crate::visit::block(&mut f.body.block, &mut g);
}

/// The message of each read in `sites`: JavaScript's `TypeError` for a member read or call of
/// `undefined` (`Cannot read properties of undefined (reading 'v')`, `this.f is not a
/// function`), else one saying the field is read before the constructor assigns it.
fn read_messages(cx: &Ctx, b: &hir::Block, sites: &[(Span, u32)]) -> FxHashMap<Span, String> {
    let site = |e: &Expr| match &e.kind {
        E::Field { index, .. } if sites.contains(&(e.span, *index)) => Some(*index),
        _ => None,
    };
    let field_of = |e: &Expr, j: u32| {
        cx.class_of(e.ty)
            .map(|(d, _)| field_name(cx, d, j))
            .unwrap_or_default()
    };
    let mut out = FxHashMap::default();
    crate::visit_ref::exprs(b, &mut |x| match &x.kind {
        E::Field { base, index, .. } if site(base).is_some() => {
            let name = field_of(base, *index);
            out.insert(
                base.span,
                format!("TypeError: Cannot read properties of undefined (reading '{name}')"),
            );
        }
        E::Call {
            callee: Callee::Indirect(c),
            ..
        } if site(c).is_some() => {
            let name = site(c)
                .map(|i| this_field_name(cx, x, i))
                .unwrap_or_default();
            out.insert(c.span, format!("TypeError: this.{name} is not a function"));
        }
        // A method of the field's own type, called on it (`this.m.get(k)`, also one it
        // inherits, called through its slot).
        E::Call { callee, args } => {
            let Some(a) = args.first().map(through_upcast) else {
                return;
            };
            if site(a).is_none() {
                return;
            }
            let method = match callee {
                Callee::Def(d, _) => Some(*d),
                Callee::Virtual { slot } => cx
                    .class_of(a.ty)
                    .and_then(|(c, _)| cx.adt(c))
                    .and_then(|ad| ad.vtable.get(*slot as usize).copied()),
                _ => None,
            };
            if let Some(d) = method.filter(|d| receiver_of(cx, *d, a.ty)) {
                let member = member_name(&cx.fn_info(d).name);
                out.entry(a.span).or_insert(format!(
                    "TypeError: Cannot read properties of undefined (reading '{member}')"
                ));
            }
        }
        _ => {}
    });
    for &(span, idx) in sites {
        out.entry(span).or_insert_with(|| {
            format!(
                "TypeError: this.{} is read before the constructor assigns it",
                field_by_index(cx, b, idx)
            )
        });
    }
    out
}

/// `e` without the upcasts around it (a receiver passed to a base class's method).
fn through_upcast(e: &Expr) -> &Expr {
    match &e.kind {
        E::Upcast(x) => through_upcast(x),
        _ => e,
    }
}

/// Is function `d` a method of type `t` (or of a class `t` extends), so that a call of it with
/// a `t` first is a member call on that value?
fn receiver_of(cx: &Ctx, d: DefId, t: crate::hir::TyId) -> bool {
    let info = cx.fn_info(d);
    match cx.ty.kind(t) {
        crate::hir::TyKind::Map(..) => info.name.contains("Map."),
        _ if info.this.is_none() => false,
        _ => match (cx.class_of(t), info.owner) {
            (Some((c, _)), Some(o)) => cx.class_extends(c, o),
            _ => false,
        },
    }
}

/// The member a method's name is (`size` of `std/prelude/map::Map.size`).
fn member_name(qualified: &str) -> String {
    qualified
        .rsplit(['.', ':'])
        .next()
        .unwrap_or(qualified)
        .to_string()
}

/// The name of field `idx` of `this`, read in a method whose body is `b` (`this`'s class).
fn field_by_index(cx: &Ctx, b: &hir::Block, idx: u32) -> String {
    let mut name = String::new();
    crate::visit_ref::exprs(b, &mut |x| {
        if let E::Field { base, index, .. } = &x.kind {
            if *index == idx && name.is_empty() {
                name = cx
                    .class_of(base.ty)
                    .map(|(d, _)| field_name(cx, d, idx))
                    .unwrap_or_default();
            }
        }
    });
    name
}

fn this_field_name(cx: &Ctx, call: &Expr, idx: u32) -> String {
    let E::Call {
        callee: Callee::Indirect(c),
        ..
    } = &call.kind
    else {
        return String::new();
    };
    let E::Field { base, .. } = &c.kind else {
        return String::new();
    };
    cx.class_of(base.ty)
        .map(|(d, _)| field_name(cx, d, idx))
        .unwrap_or_default()
}

/// Wraps each read of `left` as `{ if (FieldUnset(this.f)) panic(message); this.f }`, once.
struct Guard {
    left: Vec<(Span, u32)>,
    messages: FxHashMap<Span, String>,
    types: (crate::hir::TyId, crate::hir::TyId, crate::hir::TyId),
}

impl crate::visit::VisitMut for Guard {
    fn expr(&mut self, e: &mut Expr) {
        let E::Field { index, .. } = &e.kind else {
            return;
        };
        let Some(at) = self
            .left
            .iter()
            .position(|&(s, i)| s == e.span && i == *index)
        else {
            return;
        };
        self.left.swap_remove(at);
        let (bool_, never, str_) = self.types;
        let span = e.span;
        let msg = self.messages.get(&span).cloned().unwrap_or_default();
        let mk = |kind: E, ty| Expr { kind, ty, span };
        let read = e.clone();
        // The test forms the field's place only: a borrow, so an unset pointer is never
        // counted.
        let mut place = read.clone();
        if let E::Field { mode, .. } = &mut place.kind {
            *mode = hir::UseMode::Borrow;
        }
        let unset = mk(
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::FieldUnset),
                args: vec![place],
            },
            bool_,
        );
        let stop = mk(
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::Panic),
                args: vec![mk(E::Lit(hir::Lit::Str(msg)), str_)],
            },
            never,
        );
        let test = hir::Stmt {
            kind: SK::If {
                cond: unset,
                then: hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: SK::Expr(stop),
                        span,
                    }],
                    value: None,
                    span,
                },
                els: None,
            },
            span,
        };
        let ty = e.ty;
        *e = mk(
            E::Block(hir::Block {
                stmts: vec![test],
                value: Some(Box::new(read)),
                span,
            }),
            ty,
        );
    }
}

/// The methods `target`, called on a `class` (or subclass) receiver, may run.
fn methods_of(cx: &Ctx, class: DefId, target: Target) -> Vec<DefId> {
    match target {
        Target::Method(m) => vec![m],
        Target::Ctor(_) => vec![],
        Target::Slot(slot) => {
            let mut out = vec![];
            for d in (0..cx.info.len() as u32).map(DefId) {
                let Some(a) = cx.adt(d) else { continue };
                if (d == class || is_subclass(cx, d, class))
                    && a.vtable
                        .get(slot as usize)
                        .is_some_and(|m| !out.contains(m))
                {
                    out.push(a.vtable[slot as usize]);
                }
            }
            out
        }
    }
}

/// Is `d` a (transitive) subclass of `of`?
/// The own fields of each subclass of `class` that hold no value before they are assigned.
fn subclass_fields(cx: &Ctx, class: DefId) -> Vec<(DefId, Vec<u32>)> {
    let mut out = vec![];
    for i in 0..cx.defs.len() {
        let sub = DefId(i as u32);
        let Some(a) = cx.adt(sub) else { continue };
        if a.base.is_none() || !is_subclass(cx, sub, class) {
            continue;
        }
        let fields: Vec<u32> = (a.own_fields_start..a.fields.len())
            .map(|f| f as u32)
            .filter(|&f| holds_no_value(cx, sub, f))
            .collect();
        if !fields.is_empty() {
            out.push((sub, fields));
        }
    }
    out
}

fn is_subclass(cx: &Ctx, d: DefId, of: DefId) -> bool {
    let mut cur = d;
    for _ in 0..64 {
        let Some(b) = cx.adt(cur).and_then(|a| a.base) else {
            return false;
        };
        let Some((b, _)) = cx.class_of(b) else {
            return false;
        };
        if b == of {
            return true;
        }
        cur = b;
    }
    false
}

/// The class of `class`'s ancestry (itself included) that declares field `f` of its layout.
fn declarer(cx: &Ctx, class: DefId, f: u32) -> DefId {
    let mut cur = class;
    for _ in 0..64 {
        let Some(a) = cx.adt(cur) else { return cur };
        if f as usize >= a.own_fields_start {
            return cur;
        }
        match a.base.and_then(|b| cx.class_of(b)) {
            Some((b, _)) => cur = b,
            None => return cur,
        }
    }
    cur
}

fn field_name(cx: &Ctx, class: DefId, f: u32) -> String {
    cx.adt(class)
        .and_then(|a| a.fields.get(f as usize))
        .map_or(String::new(), |fl| fl.name.clone())
}

/// A read of `this.f` that may run before `f` is assigned: the field (declaring class, index),
/// the method that reads it and where.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Read {
    field: (DefId, u32),
    method: DefId,
    span: Span,
}

/// The reads (`Read`) each method makes through `this` of fields it hasn't assigned itself,
/// following its calls on `this` (what a callee reads counts where the caller has not assigned
/// it before the call).
#[derive(Default)]
struct Reads {
    memo: FxHashMap<DefId, Vec<Read>>,
    busy: FxHashSet<DefId>,
}

impl Reads {
    fn of(&mut self, cx: &Ctx, methods: &[DefId]) -> FxHashSet<Read> {
        let mut out = FxHashSet::default();
        for &m in methods {
            out.extend(self.summary(cx, m));
        }
        out
    }

    fn summary(&mut self, cx: &Ctx, m: DefId) -> Vec<Read> {
        if let Some(s) = self.memo.get(&m) {
            return s.clone();
        }
        // A method that calls itself: what it reads is found on the way in.
        if !self.busy.insert(m) {
            return vec![];
        }
        let mut out: Vec<Read> = vec![];
        if let (Some(owner), Some(Some(Def::Fn(f)))) =
            (method_owner(cx, m), cx.defs.get(m.0 as usize))
        {
            let n = cx.adt(owner).map_or(0, |a| a.fields.len()) as u32;
            let mut flow = ReadFlow::new(LocalId(0), (0..n).collect());
            flow.block(&f.body.block, Some(vec![]));
            for (i, span) in std::mem::take(&mut flow.unassigned_reads) {
                let r = Read {
                    field: (declarer(cx, owner, i), i),
                    method: m,
                    span,
                };
                if !out.contains(&r) {
                    out.push(r);
                }
            }
            for (target, _, unassigned) in std::mem::take(&mut flow.calls) {
                for callee in methods_of(cx, owner, target) {
                    for r in self.summary(cx, callee) {
                        // A field of a subclass of `owner` (past its layout) is never assigned
                        // here; one of `owner`'s counts if not assigned before the call.
                        let i = r.field.1;
                        if (i >= n || unassigned.contains(&i)) && !out.contains(&r) {
                            out.push(r);
                        }
                    }
                }
            }
        }
        self.busy.remove(&m);
        self.memo.insert(m, out.clone());
        out
    }
}

/// Does the slot of field `f` of `class` hold no value before the field is assigned: is it a
/// class instance, a `Map` or a function, whose set value never has 0 in its first word? Only
/// those reads are tested. Any other type keeps the zero read (a number, `false`, `""`, an
/// empty array, `null`, an enum's or a tuple's zero; docs: classes). A type parameter is
/// tested, and lowering keeps the test only where it is one of the first kind.
fn holds_no_value(cx: &Ctx, class: DefId, f: u32) -> bool {
    let Some(fl) = cx.adt(class).and_then(|a| a.fields.get(f as usize)) else {
        return false;
    };
    use crate::hir::TyKind as T;
    match cx.ty.kind(fl.ty) {
        T::Adt(..) => cx.class_of(fl.ty).is_some(),
        // A type parameter: tested where it is one of those (velt_vir `field_unset`).
        T::Map(..) | T::FnPtr { .. } | T::Closure(_) | T::Param(_) => true,
        _ => false,
    }
}

/// The class whose method `m` is (with a `this` parameter), if it is one.
fn method_owner(cx: &Ctx, m: DefId) -> Option<DefId> {
    let info = cx.info.get(m.0 as usize)?;
    let crate::defs::DefInfo::Fn(f) = info else {
        return None;
    };
    f.this.as_ref()?;
    f.owner
}
