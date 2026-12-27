//! `const x = node.left` bound by reference (`crate::body::const_borrow`): the binding points
//! into `node`, so the rest of its block must not modify or move `node.left` or anything that
//! owns it (`node.left = …`, `node = …`, `node.reset()`), which could free what `x` points to.
//! Changing `x`'s own contents (`x.v = 1`) or unrelated fields (`node.right = …`) is fine.
//! `const me = this` names the object itself, which nothing can replace: only using `me`
//! together with `this` (`super::this_alias`) ends the borrow.
//! When the block does change it, `x` becomes a share of the value instead (semantics stage 2:
//! `x` keeps referring to the object, like in JS); only values that cannot be shared (promises)
//! report the conflict.

use velt_common::{Diagnostic, Span};

use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, LocalDef, PassMode, Pat, PatKind, Stmt,
    StmtKind as S, TyKind, UseMode,
};
use crate::visit::{self, VisitMut};

use super::intrinsic_code::{runs_program_code, Code};
use super::iteration::contains;
use super::stores::{primitive, Path, Stores};
use super::this_alias;
use super::uses::{bind_aliases, inner_aliases, Access, Aliases, Collector, Place, Proj, Use};
use rustc_hash::{FxHashMap, FxHashSet};

thread_local! {
    /// While a unit's bodies are looked at again for what a program could change
    /// ([`says_what_is_open`]): 1, a call of an interface's method or of an overridden one may
    /// replace what its arguments own; 2, one of any method a class of the program could override;
    /// 3, any call.
    static OPEN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

fn overridable(cx: &crate::ctx::Ctx, d: DefId) -> bool {
    cx.try_fn(d)
        .is_some_and(|f| f.owner.is_some() && f.kind == crate::defs::FnKind::Method)
}

/// With `VELT_UNITS_OPEN`, name function `d` of a unit when a `const` of `before` that is borrowed
/// in `after` would be a share if a program supplied the methods it calls.
fn says_what_is_open(
    col: &Collector,
    d: DefId,
    locals: &[LocalDef],
    shared: &[bool],
    (before, after): (&Block, &Block),
) {
    let decided = format!("{after:?}");
    for level in [1, 2, 3] {
        OPEN.set(level);
        let mut again = before.clone();
        check_body(col, locals, shared, &mut again, &mut vec![]);
        OPEN.set(0);
        if format!("{again:?}") != decided {
            let name = &col.cx.fn_info(d).name;
            crate::units::at::units_say(format_args!("open {level} {name}"));
            break;
        }
    }
}

/// [`check_body`] of function `d`, whose body is `body`; a check that makes a unit says with
/// `VELT_UNITS_OPEN` whether a program could change the answer.
pub(super) fn check_fn(
    col: &Collector,
    d: DefId,
    shared: &[bool],
    body: &mut Block,
    out: &mut Vec<Diagnostic>,
) {
    let says = col.cx.units_stage == crate::units::Stage::Std
        && std::env::var_os("VELT_UNITS_OPEN").is_some();
    let before = says.then(|| body.clone());
    check_body(col, col.locals, shared, body, out);
    if let Some(before) = before {
        says_what_is_open(col, d, col.locals, shared, (&before, body));
    }
}

/// Check every by-reference `const` in function body `body` (nested blocks included).
fn check_body(
    col: &Collector,
    locals: &[LocalDef],
    shared: &[bool],
    body: &mut Block,
    out: &mut Vec<Diagnostic>,
) {
    let mut v = Lets {
        col,
        names: col.aliases.clone(),
        locals,
        shared,
        out,
    };
    v.scan(body);
    visit::block(body, &mut v);
}

/// Visits every block of a body once: the statements of each are checked in `scan`.
struct Lets<'c, 'a, 'm> {
    col: &'c Collector<'a, 'm>,
    /// The names bound by reference so far, each with the place it refers to: a write through one
    /// (`const t = this.t; const old = this.t.o; t.o = …`) is a write of that place. One that
    /// became a share refers to a counted object, whose parts lowering shares.
    names: Aliases,
    locals: &'c [LocalDef],
    /// Per local: is its value shared (`Ctx::is_shared_value`)?
    shared: &'c [bool],
    out: &'c mut Vec<Diagnostic>,
}

impl Lets<'_, '_, '_> {
    fn scan(&mut self, b: &mut Block) {
        for i in 0..b.stmts.len() {
            let (head, rest) = b.stmts.split_at_mut(i + 1);
            let mut value = b.value.as_deref_mut();
            let col = Collector {
                aliases: &self.names,
                names: true,
                ..*self.col
            };
            super::pattern_borrow::mark_changed(
                &col,
                self.locals,
                self.shared,
                &mut head[i],
                rest,
                value.as_deref_mut(),
                self.out,
            );
            if let Some((d, by_value)) = check_let(&col, self.locals, &mut head[i], rest, value) {
                match share_binding(&mut head[i], self.shared, by_value) {
                    true => {}
                    false => self.out.push(d),
                }
            }
            if let S::LetPat { pat, init } = &head[i].kind {
                self.bind(pat, init, false);
            }
        }
    }

    /// Add the names `pat` binds by reference into `value` (`element`: into each element of it).
    fn bind(&mut self, pat: &Pat, value: &Expr, element: bool) {
        let col = Collector {
            aliases: &self.names,
            ..*self.col
        };
        if let Some((mut place, _)) = col.place_of(value) {
            if element {
                place.proj.push(Proj::Index);
            }
            bind_aliases(&mut self.names, pat, &place, false);
        }
    }
}

impl VisitMut for Lets<'_, '_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            S::If { then, els, .. } => {
                self.scan(then);
                if let Some(b) = els {
                    self.scan(b);
                }
            }
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                self.bind(binding, iter, true);
                self.scan(body);
            }
            S::While { body, .. } | S::Block(body) => self.scan(body),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.scan(body);
                if let Some((_, b)) = catch {
                    self.scan(b);
                }
                if let Some(b) = finally {
                    self.scan(b);
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let E::Block(b) = &mut e.kind {
            self.scan(b);
        }
    }
}

/// The first change of the place `s` (a by-reference `const`) borrows, in the statements after it,
/// and whether only a function value can make it (`changed_by_function_value`).
pub(super) fn check_let(
    col: &Collector,
    locals: &[LocalDef],
    s: &mut Stmt,
    rest: &mut [Stmt],
    value: Option<&mut Expr>,
) -> Option<(Diagnostic, bool)> {
    let S::LetPat { pat, init } = &s.kind else {
        return None;
    };
    let PatKind::Binding(l, UseMode::Borrow) = pat.kind else {
        return None;
    };
    // `const c = a.load()` (`borrowed_load`) refers into the `Atomic`: its place is the
    // receiver's, which dropping or replacing would release.
    let (place, _) = col
        .place_of(init)
        .or_else(|| col.place_of(load_receiver(init)?))?;
    let at = init.span;
    let text = col.text(init);
    let mut uses = vec![];
    if let Some(this) = this_local(col, init) {
        return this_alias::conflict(col, l, this, rest, value).map(|span| {
            let name = &col.locals[l.0 as usize].name;
            let d = changed_while_borrowed("this", Access::Unique, span, name, "this", at);
            (d, false)
        });
    }
    // A write through a name the statements bind by reference (`const it = s.inner; it.name = …`)
    // is one of what it refers to.
    let aliases = inner_aliases(col, rest.iter());
    let named = aliases.as_ref().map(|aliases| Collector {
        aliases,
        names: true,
        ..*col
    });
    let col = named.as_ref().unwrap_or(col);
    let mut value = value;
    col.nested_stmts(rest, value.as_deref_mut(), &mut uses);
    // The arguments that are places, read (`S(q)` gives `q` to a `q: T` it only reads), are
    // uses too: the call may replace below them all the same.
    let (arg_stores, reads, hook_reads) = call_arg_stores(col, rest, value.as_deref_mut());
    uses.extend(reads);
    // A change through another param that may be the same value as the place's root (`f(a, a)`
    // of `f(w, q)`, with `const x = w.c; KK(q)`) changes the place too, unless the call replaces
    // nothing on the way to it (`stores.rs`: `touch(q)` with `q.c.s = "b"`).
    let group = |l| col.params.get(&l);
    let beside = |u: &Use| {
        let as_root = Place {
            root: place.root,
            proj: u.place.proj.clone(),
        };
        u.place.root != place.root
            && group(u.place.root).is_some_and(|g| group(place.root) == Some(g))
            && contains(&as_root, &place)
            && arg_stores
                .get(&u.span)
                .is_none_or(|paths| replaces_on_the_way(paths, &as_root, &place))
    };
    // An argument the call only reads changes the place when the call may replace something on
    // the way to it all the same: through a conversion or method its param's type does not
    // name (`S<T>(q)` with `${q}` running a `toString` that replaces `q.c`), or as `stores.rs`
    // records. A conversion, a print or a callee running code not known here (not given the
    // value as `any`) may run only the hooks of the objects on the way from the argument to the
    // place (`const wins = p.batchWindows; p.innerSlot(..)` keeps the reference: a `Pool` has
    // none).
    let read_replaced = |u: &Use| {
        let Some(paths) = arg_stores.get(&u.span) else {
            return false;
        };
        if hook_reads.contains(&u.span) && !hooks_on_the_way(col, init, u.place.proj.len()) {
            return false;
        }
        let as_root = Place {
            root: place.root,
            proj: u.place.proj.clone(),
        };
        let same = u.place.root == place.root
            || group(u.place.root).is_some_and(|g| group(place.root) == Some(g));
        same && replaces_on_the_way(paths, &as_root, &place)
    };
    // A `push` to the array the place is an element of (`const cur = queue[head]` with
    // `queue.push(nb)` below) leaves the element as it is: it adds one, and may move them all
    // to a larger buffer, but the local holds the element's object, a class instance, which
    // no push releases.
    let element_object = col.cx.class_of(init.ty).is_some();
    let pushed_beside = |u: &Use| {
        u.grows
            && element_object
            && u.place.root == place.root
            && place.proj.len() == u.place.proj.len() + 1
            && place.proj.starts_with(&u.place.proj)
            && place.proj.last() == Some(&Proj::Index)
    };
    // What is done to another name of the place (`const v = xs[0]; const w = xs[1]; f(w)`) leaves
    // the value in it: only something above the place can replace that.
    let other_name = |u: &Use| u.named && u.place.proj.len() >= place.proj.len();
    let changes = |u: &Use| match u.access {
        _ if other_name(u) => false,
        Access::Shared => read_replaced(u),
        _ if pushed_beside(u) => false,
        _ => contains(&u.place, &place) || beside(u),
    };
    let by_value = !uses.iter().any(changes);
    if let Some(u) = changed_by_function_value(col, rest, value, &place) {
        uses.push(u);
    }
    let hit = uses.into_iter().find(changes)?;
    let name = &locals[l.0 as usize].name;
    let d = changed_while_borrowed(&hit.text, hit.access, hit.span, name, &text, at);
    Some((d, by_value))
}

/// May a conversion of one of the objects on the way from an argument `depth` steps below the
/// root to the place `init` reads (the argument included, the place not) run a hook of the
/// program (`runs_code::converts_with_hooks`)? True when a step is not seen (an alias).
fn hooks_on_the_way(col: &Collector, init: &Expr, depth: usize) -> bool {
    let mut e = init;
    loop {
        let base = match &e.kind {
            E::Field { base, .. }
            | E::Index { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => base,
            // The root: every object from it down was looked at.
            _ => return col.place_of(e).is_none_or(|(p, _)| p.proj.len() > depth),
        };
        let Some((p, _)) = col.place_of(base) else {
            return true;
        };
        if p.proj.len() < depth {
            return false;
        }
        if super::runs_code::converts_with_hooks(col.cx, base.ty) {
            return true;
        }
        e = base;
    }
}

/// Does a call that may replace `paths` below its argument at `arg` replace a place on the way
/// to `part` (or `part` itself)?
fn replaces_on_the_way(paths: &[Path], arg: &Place, part: &Place) -> bool {
    paths.iter().any(|s| {
        let mut at = arg.clone();
        at.proj.extend(s);
        contains(&at, part)
    })
}

/// For each argument of a call in `rest` and `value` whose callees are known (`stores.rs`),
/// where it is: the paths the call may replace below it; and those arguments that are places,
/// as reads.
fn call_arg_stores(
    col: &Collector,
    rest: &mut [Stmt],
    value: Option<&mut Expr>,
) -> (FxHashMap<Span, Vec<Path>>, Vec<Use>, FxHashSet<Span>) {
    /// The collector; where each argument is, with the paths the call may replace below it; the
    /// read uses; and those of them that may only convert or print the value (through hooks).
    struct Args<'c, 'a, 'm>(
        &'c Collector<'a, 'm>,
        FxHashMap<Span, Vec<Path>>,
        Vec<Use>,
        FxHashSet<Span>,
    );
    impl Args<'_, '_, '_> {
        /// Argument `x` (unwrapped), which the call may replace `paths` below.
        fn record(&mut self, x: &Expr, paths: Vec<Path>) {
            if let Some((place, _)) = self.0.place_of(x) {
                self.2.push(Use {
                    place,
                    access: Access::Shared,
                    span: x.span,
                    text: self.0.text(x),
                    captured: false,
                    capture: None,
                    identity: false,
                    inside: false,
                    named: self.0.is_name(x),
                    grows: false,
                });
            }
            self.1.insert(x.span, paths);
        }
    }
    impl VisitMut for Args<'_, '_, '_> {
        fn expr(&mut self, e: &mut Expr) {
            let stores = self.0.stores;
            // `new C(..)` calls `C`'s constructor (none: field initializers, which see no
            // argument).
            let (known, runs, args) = match &e.kind {
                E::New { def, args, .. } => {
                    let ctor = self.0.cx.adt(*def).and_then(|a| a.ctor);
                    let known = ctor.and_then(|c| stores.of_fn(c)).map(<[Path]>::to_vec);
                    (
                        known,
                        ctor.is_some_and(|c| Stores::runs_code_fn(self.0.cx, c)),
                        args,
                    )
                }
                E::Call { callee, args } => {
                    let runs = match callee {
                        Callee::Intrinsic(_) => false,
                        _ => stores.runs_code(self.0.cx, callee, args),
                    };
                    (None, runs, args)
                }
                _ => return,
            };
            let known = match &e.kind {
                E::New { .. } => known,
                E::Call {
                    callee: Callee::Intrinsic(i),
                    ..
                } => {
                    // One that may run a method of the program on an argument may replace
                    // anything below it: a conversion or print only through the hooks of the
                    // objects on the way (`hooks_on_the_way`), a call of code it is given or an
                    // operation on an `any` through anything (`intrinsic_code.rs`).
                    for a in args {
                        if super::stores::runs_methods(self.0.cx, *i, a) {
                            let hooks = runs_program_code(*i) == Code::Hooks;
                            if hooks && !matches!(self.0.cx.ty.kind(a.ty), TyKind::Dyn(..)) {
                                self.3.insert(a.span);
                            }
                            self.record(a, vec![vec![]]);
                        }
                    }
                    return;
                }
                E::Call { callee, .. } => stores.of_call(self.0.cx, callee, args),
                _ => return,
            };
            // A function not known here that may run code not known where it is called
            // (`runs_code.rs`: a conversion of a type parameter's value, `${q}` with `q: T`, in it
            // or in anything it calls, generic or not) may convert what it is given, which may
            // replace anything below it through the hooks on the way. Given a value as `any`,
            // `unknown` or an interface, it may call any of its methods. One that runs no such
            // code changes what it is given only where it takes it `BorrowMut`.
            for a in args {
                let mut x = a;
                let mut at = vec![x.span];
                let mut dyn_ = matches!(x.kind, E::ToDyn { .. });
                // Through the conversions to the param's type: a supertype, `| null`, `any`, a
                // union (`wrap(q)` with `wrap(q: A2 | B2)`).
                loop {
                    x = match &x.kind {
                        E::Upcast(y) | E::WrapSome(y) | E::ToDyn { expr: y, .. } | E::Cast(y) => y,
                        E::Variant { args, .. } if args.len() == 1 => &args[0],
                        _ => break,
                    };
                    at.push(x.span);
                    dyn_ |= matches!(x.kind, E::ToDyn { .. });
                }
                // A known callee that changes an argument takes it `BorrowMut`, a use of its
                // own; only one that may run code not known here makes a read a use. The read use
                // of a value given as `any`, `unknown` or an interface is defensive: such a value
                // is moved or shared into it today, so no program reaches it.
                let (paths, read) = match &known {
                    Some(p) => (p.clone(), false),
                    None if runs || dyn_ => (vec![vec![]], !primitive(self.0.cx, x.ty)),
                    None => continue,
                };
                at.pop();
                for s in at {
                    self.1.insert(s, paths.clone());
                }
                match read {
                    true => {
                        if !dyn_ {
                            self.3.insert(x.span);
                        }
                        self.record(x, paths)
                    }
                    false => {
                        self.1.insert(x.span, paths);
                    }
                }
            }
        }
    }
    let mut v = Args(col, FxHashMap::default(), vec![], FxHashSet::default());
    for s in rest {
        visit::stmt(s, &mut v);
    }
    if let Some(e) = value {
        visit::expr(e, &mut v);
    }
    (v.1, v.2, v.3)
}

/// The receiver of `init` when it is an `Atomic`'s `load` (bound by reference only for an
/// `Atomic` of a reference).
fn load_receiver(init: &Expr) -> Option<&Expr> {
    match &init.kind {
        E::Call {
            callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::AtomicLoad),
            args,
        } => args.first(),
        _ => None,
    }
}

/// `this` when `init` is the method's own `this` (`const me = this`, `crate::body::const_borrow`;
/// no other local can be named `this`).
fn this_local(col: &Collector, init: &Expr) -> Option<crate::hir::LocalId> {
    match init.kind {
        E::Local(l, _) if col.locals[l.0 as usize].name == "this" => Some(l),
        _ => None,
    }
}

/// Turn the by-reference `const` `s` into an owned share of the place it referred to; false
/// when its value cannot be shared. Changed only `by_value`, it stays bound by reference to a share
/// of the place, and lowering, which knows what is written, may keep the plain reference.
fn share_binding(s: &mut Stmt, shared: &[bool], by_value: bool) -> bool {
    let S::LetPat { pat, init } = &mut s.kind else {
        return false;
    };
    let PatKind::Binding(l, UseMode::Borrow) = pat.kind else {
        return false;
    };
    if !shared[l.0 as usize] {
        return false;
    }
    if by_value {
        super::super::soft::make_share(init);
        return true;
    }
    let mut init = init.clone();
    super::super::soft::make_share(&mut init);
    s.kind = S::Let {
        local: l,
        init: Some(init),
    };
    true
}

fn changed_while_borrowed(
    what: &str,
    access: Access,
    span: Span,
    name: &str,
    text: &str,
    at: Span,
) -> Diagnostic {
    let verb = if access == Access::Move {
        "move"
    } else {
        "modify"
    };
    Diagnostic::error(
        format!("cannot {verb} `{what}` while `{name}` refers to `{text}`"),
        span,
    )
    .with_label(at, format!("`{name}` refers to `{text}` from here"))
    .with_note(format!(
        "`{name}` is the value stored in `{text}`, not a copy; declare `{name}` after the change, or copy the value with `.clone()`"
    ))
}

/// A call through a function value, or to a function, constructor or method chosen at run time
/// that passes the param on to one (`crate::value_params`), given what owns `place` (`const x = a.b; g(a)`): its params read as
/// borrows however the function value changes them, as it may replace `a.b`.
fn changed_by_function_value(
    col: &Collector,
    rest: &mut [Stmt],
    value: Option<&mut Expr>,
    place: &Place,
) -> Option<Use> {
    let mut v = ValueCalls {
        col,
        place,
        equal: false,
        hit: None,
        call_stores: None,
    };
    for s in rest {
        visit::stmt(s, &mut v);
    }
    if let Some(e) = value {
        visit::expr(e, &mut v);
    }
    v.hit
}

/// `crate::value_params::Calls` while the program is being checked.
pub(super) struct Checking<'c, 'm>(pub &'c crate::ctx::Ctx<'m>);

impl<'c> crate::value_params::Calls<'c> for Checking<'c, '_> {
    fn method_name(&self, callee: &Callee, args: &[Expr]) -> Option<&'c str> {
        method_name(self.0, callee, args)
    }

    fn ctor(&self, class: crate::hir::DefId) -> Option<crate::hir::DefId> {
        self.0.adt(class)?.ctor
    }
}

/// The name of the method a call chooses at run time (`crate::value_params`), when the receiver's
/// type says.
///
/// In the check of a unit none has a name: a program's class may have a method of the name that hands
/// its param to a function value, which only a method without a name is taken for.
fn method_name<'c>(cx: &'c crate::ctx::Ctx, callee: &Callee, args: &[Expr]) -> Option<&'c str> {
    if cx.units_stage == crate::units::Stage::Std {
        return None;
    }
    let iface = |d, slot: &u32| {
        let m = cx.iface(d)?.methods.get(*slot as usize)?;
        Some(m.name.as_str())
    };
    match callee {
        Callee::Virtual { slot } => {
            let (class, _) = cx.class_of(args.first()?.ty)?;
            let m = *cx.vtable_of(class)?.get(*slot as usize)?;
            Some(cx.try_fn(m)?.name.as_str())
        }
        Callee::Dyn { slot, .. } => match cx.ty.kind(args.first()?.ty) {
            TyKind::Dyn(d, _) => iface(*d, slot),
            _ => None,
        },
        Callee::ParamMethod { iface: d, slot, .. } => iface(*d, slot),
        _ => None,
    }
}

/// The same for the body of a loop over `place`, or (`equal`) given `place` itself too: a function
/// value given the array may empty it.
pub(super) fn handed_to_function_value(
    col: &Collector,
    body: &mut Block,
    place: &Place,
    equal: bool,
) -> Option<Use> {
    let mut v = ValueCalls {
        col,
        place,
        equal,
        hit: None,
        call_stores: None,
    };
    visit::block(body, &mut v);
    v.hit
}

struct ValueCalls<'c, 'a, 'm> {
    col: &'c Collector<'a, 'm>,
    place: &'c Place,
    equal: bool,
    hit: Option<Use>,
    /// What the call being looked at may replace below its arguments, when its callees are known
    /// (`stores.rs`): a part of another param it replaces nothing on the way to stays put.
    call_stores: Option<Vec<Path>>,
}

impl ValueCalls<'_, '_, '_> {
    /// The arguments `bits` says.
    fn arguments(&mut self, args: &[Expr], bits: u64) {
        for (i, a) in args.iter().enumerate().take(64) {
            if bits >> i & 1 == 1 {
                self.argument(a);
            }
        }
    }

    /// Argument `a` of such a call, when it is what owns the place.
    fn argument(&mut self, a: &Expr) {
        let mut x = a;
        while let E::Upcast(y) | E::WrapSome(y) | E::ToDyn { expr: y, .. } | E::Cast(y) = &x.kind {
            x = y;
        }
        let Some((p, _)) = self.col.place_of(x) else {
            return;
        };
        let col = self.col;
        self.owner(p, a.span, || col.text(x));
    }

    /// The captures of closure `def`, written (`e`) or run (a held closure's call) at `span`,
    /// that the closure may hand to a function value: `const h = () => KK(q); const x = w.c;
    /// h();` runs `KK(q)`.
    fn captures(&mut self, def: DefId, span: Span) {
        let col = self.col;
        let Some(Def::Fn(c)) = &col.cx.defs[def.0 as usize] else {
            return;
        };
        let bits = col.value_params.of_args(def, c.params.len());
        for (k, cap) in c.captures.iter().enumerate().take(64) {
            let held = matches!(cap.mode, PassMode::BorrowMut | PassMode::Owned);
            if held || bits >> k & 1 == 1 {
                let outer = cap.outer;
                let text = || col.locals[outer.0 as usize].name.clone();
                self.owner(col.root(outer), span, text);
            }
        }
    }

    /// `p`, used at `span`, when it is what owns the place.
    fn owner(&mut self, p: Place, span: Span, text: impl FnOnce() -> String) {
        // Another param that may be the same value as the one the place is in (`f(a, a)` of
        // `f(w, q)`, with `const x = w.c; KK(q)` or `const x = w.xs[0]; KX(q.xs)`) may own it
        // too: its part is taken as the same part of the place's root.
        let group = |l| self.col.params.get(&l);
        let beside = p.root != self.place.root
            && group(p.root).is_some_and(|g| group(self.place.root) == Some(g));
        let at = match beside {
            true => Place {
                root: self.place.root,
                proj: p.proj.clone(),
            },
            false => p.clone(),
        };
        let mut owner =
            (self.equal || at.proj.len() < self.place.proj.len()) && contains(&at, self.place);
        if let (true, Some(paths)) = (beside, &self.call_stores) {
            // What the loop binds is an element of the place.
            let mut part = self.place.clone();
            if self.equal {
                part.proj.push(Proj::Index);
            }
            owner &= replaces_on_the_way(paths, &at, &part);
        }
        if owner && self.hit.is_none() {
            self.hit = Some(Use {
                place: p,
                access: Access::Unique,
                span,
                text: text(),
                captured: false,
                capture: None,
                identity: false,
                inside: false,
                named: false,
                grows: false,
            });
        }
    }
}

impl VisitMut for ValueCalls<'_, '_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::New { def, args, .. } = &e.kind {
            let bits = self.col.value_params.of_new(*def, args.len());
            return self.arguments(args, bits);
        }
        if let E::Closure(def) = e.kind {
            return self.captures(def, e.span);
        }
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let stores = self.col.stores;
        self.call_stores = match self.col.held_call(callee) {
            Some(d) => stores.of_fn(d).map(<[Path]>::to_vec),
            None => stores.of_call(self.col.cx, callee, args),
        };
        if let Some(def) = self.col.held_call(callee) {
            self.captures(def, e.span);
        }
        let open = OPEN.get();
        match callee {
            Callee::Dyn { .. } | Callee::ParamMethod { .. } | Callee::Virtual { .. }
                if open > 0 =>
            {
                self.arguments(args, u64::MAX)
            }
            Callee::Def(d, _) if open > 1 && overridable(self.col.cx, *d) => {
                self.arguments(args, u64::MAX)
            }
            // A conversion, a print, a comparison: a `toString`, `valueOf` or `toJSON` of the
            // program's, a trap or a getter.
            Callee::Intrinsic(_) if open > 2 => {
                let objects = (args.iter()).filter(|a| !primitive(self.col.cx, a.ty));
                objects.for_each(|a| self.argument(a));
            }
            Callee::Def(..) if open > 2 => self.arguments(args, u64::MAX),
            Callee::Indirect(_) => args.iter().for_each(|a| self.argument(a)),
            Callee::Def(d, _) => {
                use crate::ownership::by_program::{may_be_another, may_override};
                let cx = self.col.cx;
                let bits = match may_override(cx, *d) || may_be_another(cx, *d) {
                    true => u64::MAX,
                    false => self.col.value_params.of_args(*d, args.len()),
                };
                self.arguments(args, bits);
            }
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                let name = method_name(self.col.cx, callee, args);
                let bits = self.col.value_params.of_method(name, args.len());
                self.arguments(args, bits);
            }
            _ => {}
        }
        self.call_stores = None;
    }
}
