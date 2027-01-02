//! Where a typed proxy's field reads count its traps' errors (#4396, `FnCx::proxy_field_src`).
//!
//! Only in a program whose own code makes a proxy with a handler that may have a `get` or `set`
//! trap (q191): one made with an empty handler (`new Proxy(target, {})`), or with only other
//! traps (an `apply` or a `has` trap), reads and writes its target as a plain object does, so
//! its reads count nothing and compile as before (`program_has_traps`).
//!
//! Not in the functions a check refused as values (`throws::proxy_fields`). A function is
//! refused where a function type allows no throw (a `sort` comparator) as whatever value holds
//! it: a named function, a closure, or a `const` holding either (`const byRank = (a, b) => …`,
//! `const byRank = function (…) {…}`, `const cmp = byRank`). Each is kept by the declaration
//! span of the function behind the value, so the next check turns the reads off in that
//! function only, and the program's other reads keep their errors.

use std::collections::{BTreeMap, BTreeSet};

use velt_common::Span;
use velt_syntax::ast;

use super::proxy_refusals::{may_refuse, REFUSING};
use crate::body::stmt_shapes::closure_def;
use crate::body::{FnCx, Frame};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{self, DefId};
use crate::resolve::TyEnv;

/// The bits of [`FnCx::program_facts`]: the lowest are [`TRAPS`]' and [`REFUSING`]'s
/// (`FnCx::find_traps`), and each other question has one here, so that no two share one.
///
/// A `Reflect.get` or `Reflect.set` with a receiver (`literal_receiver`).
pub(crate) const RECEIVERS: u16 = 1 << 11;
/// A getter that may throw, of an object or a class (`json_errors`).
pub(crate) const GETTER_THROWS: u16 = 1 << 12;
/// A getter that may throw, of an object.
pub(crate) const OWN_GETTER_THROWS: u16 = 1 << 13;
/// An object's own `toJSON` that may throw.
pub(crate) const OWN_JSON_THROWS: u16 = 1 << 14;
/// A property with only a getter (`getter_only`).
pub(crate) const GETTER_ONLY: u16 = 1 << 15;

const _: () = {
    let bits = [
        RECEIVERS,
        GETTER_THROWS,
        OWN_GETTER_THROWS,
        OWN_JSON_THROWS,
        GETTER_ONLY,
    ];
    let mut taken = (1 << (TRAPS.len() + REFUSING.len())) - 1;
    let mut i = 0;
    while i < bits.len() {
        assert!(taken & bits[i] == 0, "two questions share a bit");
        taken |= bits[i];
        i += 1;
    }
};

/// [`FnCx::program_facts`] of the program, found if no body asked yet.
pub(crate) fn settle_program_facts(cx: &mut Ctx) {
    let env = TyEnv::new(cx.root, &[]);
    let root = cx.root;
    FnCx::new(cx, root, env, Frame::new(FnKind::Free, None)).program_facts(0);
}

/// [`FnCx::program_traps`] of `get`, asked outside a body.
pub(crate) fn has_get_traps(cx: &mut Ctx) -> bool {
    let env = TyEnv::new(cx.root, &[]);
    let root = cx.root;
    FnCx::new(cx, root, env, Frame::new(FnKind::Free, None)).program_traps(&["get"])
}

impl FnCx<'_, '_> {
    /// Does the program's own code make a proxy whose handler may have a `get` or `set` trap
    /// (module docs)?
    pub(crate) fn program_has_traps(&mut self) -> bool {
        self.program_traps(&["get", "set"])
    }

    /// Does the program's own code make a proxy whose handler may have one of `names`, each in
    /// [`TRAPS`]? The program is walked once per check.
    pub(crate) fn program_traps(&mut self, names: &[&str]) -> bool {
        let bit = |(i, t): (usize, &&str)| u16::from(names.contains(t)) << i;
        self.program_facts(TRAPS.iter().enumerate().map(bit).sum()) != 0
    }

    /// The bits `mask` of [`Self::find_traps`], `getter_only`, `json_errors` and
    /// `literal_receiver`, found once per check.
    pub(super) fn program_facts(&mut self, mask: u16) -> u16 {
        let all = match self.cx.object_copies.trap_proxies {
            Some(all) => all,
            None => {
                let own = self.cx.source_facts().bits;
                self.find_traps() | own | self.find_json_code(own)
            }
        };
        self.cx.object_copies.trap_proxies = Some(all);
        self.cx.ask_facts(mask, all)
    }

    /// May trap `trap`, one of `proxy_refusals::REFUSING`, of a proxy the program's own code makes
    /// answer `false`?
    pub(super) fn program_refuses(&mut self, trap: &str) -> bool {
        let at = REFUSING.iter().position(|t| *t == trap);
        self.program_traps(&[trap])
            && at.is_some_and(|i| self.program_facts(1 << (TRAPS.len() + i)) != 0)
    }

    /// The traps a handler of the program's proxies may have, a bit per [`TRAPS`] entry, then one
    /// per [`REFUSING`] entry that may answer `false`.
    fn find_traps(&mut self) -> u16 {
        if !self.program_makes_proxies() {
            return 0;
        }
        let mut found = Handlers::default();
        for m in self.cx.modules.iter().filter(|m| !m.is_std) {
            velt_syntax::visit::walk_module(&m.ast, &mut found);
        }
        let all = |bits, h: &&ast::Expr| bits | traps_of(h, &found.inits);
        found.handlers.iter().fold(0, all)
    }

    /// Function value `h` refused where a function type allows what it throws: the function
    /// behind it (`held_fn_def`), kept by its declaration span, so that a program whose typed
    /// proxy's field reads counted errors is checked again with that function's reads throwing
    /// nothing (`Ctx::without_proxy_fields`).
    pub(crate) fn proxy_fn_refused(&mut self, h: &hir::Expr) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        match self.held_fn_def(h) {
            Some(d) => {
                let span = self.cx.def_spans[d.0 as usize];
                self.cx.fn_sites.proxy_refused.insert(span);
            }
            None => self.cx.fn_sites.proxy_refused_unknown = true,
        }
    }

    /// The function value `h` is: a named function, a closure, a local holding one
    /// (`Frame::fn_values`) or a module-level `const` holding one.
    fn held_fn_def(&self, h: &hir::Expr) -> Option<DefId> {
        match &unconverted(h).kind {
            hir::ExprKind::FnRef(d, _) => Some(*d),
            hir::ExprKind::Local(l, _) => self.f.fn_values.get(l).copied(),
            hir::ExprKind::Global(g) => self.global_fn_def(*g),
            _ => closure_def(unconverted(h)),
        }
    }

    /// The function module-level `const` `g` holds: its initializer's, through the constants
    /// it copies (`const cmp = byRank`).
    fn global_fn_def(&self, mut g: DefId) -> Option<DefId> {
        for _ in 0..16 {
            let DefInfo::Global(info) = &self.cx.info[g.0 as usize] else {
                return None;
            };
            if info.mutable {
                return None;
            }
            let init = unconverted(info.init.as_ref()?);
            match &init.kind {
                hir::ExprKind::FnRef(d, _) => return Some(*d),
                hir::ExprKind::Global(next) => g = *next,
                _ => return closure_def(init),
            }
        }
        None
    }

    /// `const local = h`: when `h` is a function value (`held_fn_def`), `local` holds that
    /// function (`Frame::fn_values`).
    pub(crate) fn note_fn_value(&mut self, local: hir::LocalId, h: &hir::Expr) {
        if let Some(d) = self.held_fn_def(h) {
            self.f.fn_values.insert(local, d);
        }
    }

    /// Are the typed proxy field reads being checked in a function refused as a value by an
    /// earlier check (`FnTypeSeeds::proxy_fields_off_in`): the declaration being checked, or a
    /// closure it is in? So they are from the first check on in a method that may not throw
    /// (`toString`, an error's `get message()`), which every such check would refuse. Not in a
    /// closure made there: a `catch` around its call may take the error.
    pub(crate) fn proxy_fields_off_here(&self) -> bool {
        let checked = self.cx.checking.last();
        if self.outer.is_empty() && checked.is_some_and(|d| crate::hooks::cannot_throw(self.cx, *d))
        {
            return true;
        }
        let off_in = &self.cx.fn_sites.seeds.proxy_fields_off_in;
        !off_in.is_empty() && self.checked_in(off_in)
    }

    /// Is the declaration being checked, or a closure the code is in, one of `fns` (by span)?
    pub(crate) fn checked_in(&self, fns: &rustc_hash::FxHashSet<Span>) -> bool {
        let off = |s: Option<Span>| s.is_some_and(|s| fns.contains(&s));
        let def = self
            .cx
            .checking
            .last()
            .map(|d| self.cx.def_spans[d.0 as usize]);
        off(def)
            || off(self.f.return_site.closure_at)
            || self.outer.iter().any(|f| off(f.return_site.closure_at))
    }
}

/// The handlers of the proxies some code makes.
#[derive(Default)]
struct Handlers<'a> {
    handlers: Vec<&'a ast::Expr>,
    /// What each name is given, a handler's among them.
    inits: Inits<'a>,
}

type Inits<'a> = rustc_hash::FxHashMap<&'a str, Vec<&'a ast::Expr>>;

impl<'a> velt_syntax::visit::Visit<'a> for Handlers<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        // `h.get = …`, `h[k] = …`: `h` may get a trap after its declaration.
        // `h = …` holds what it assigns, as a declaration does (`h ??= …` too:
        // the assignment itself is no object literal, so it may hold a trap).
        if let ast::ExprKind::Assign { op, target, value } = &e.kind {
            match &target.kind {
                ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => {
                    if let ast::ExprKind::Ident(n) = &object.kind {
                        self.inits.entry(n.name.as_str()).or_default().push(e);
                    }
                }
                ast::ExprKind::Ident(n) => {
                    let held = if op.is_none() { value.as_ref() } else { e };
                    self.inits.entry(n.name.as_str()).or_default().push(held);
                }
                // `[h] = …`, `({ h } = …)`: every name the pattern writes may
                // hold a trap.
                _ => {
                    #[derive(Default)]
                    struct Written<'a>(Vec<&'a str>);
                    impl<'a> velt_syntax::visit::Visit<'a> for Written<'a> {
                        fn expr(&mut self, e: &'a ast::Expr) {
                            match &e.kind {
                                ast::ExprKind::Ident(n) => self.0.push(&n.name),
                                ast::ExprKind::Object(props) => {
                                    for p in props {
                                        if let ast::ObjectProp::Shorthand(k) = p {
                                            self.0.push(&k.name);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    let mut w = Written::default();
                    velt_syntax::visit::walk_expr(target, &mut w);
                    for n in w.0 {
                        self.inits.entry(n).or_default().push(e);
                    }
                }
            }
        }
        if let ast::ExprKind::New { class, args } = &e.kind {
            if let ast::TypeExprKind::Named { path, .. } = &class.kind {
                if path.len() == 1 && path[0].name == "Proxy" {
                    // No handler written: one passed on (`new Proxy(...args)`).
                    match args.get(1) {
                        Some(h) => self.handlers.push(h),
                        None => self.handlers.push(e),
                    }
                }
            }
        }
    }
    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(n), Some(init)) = (&v.pattern.kind, &v.init) {
            self.inits.entry(n.name.as_str()).or_default().push(init);
        }
    }
}

/// The bits of [`TRAPS`] and [`REFUSING`] for handler `h` (`FnCx::find_traps`).
fn traps_of(h: &ast::Expr, inits: &Inits) -> u16 {
    let may = |(i, t): (usize, &&str)| u16::from(may_trap(h, t, inits)) << i;
    let refuses = |(i, t): (usize, &&str)| u16::from(may_refuse(h, t, inits)) << (TRAPS.len() + i);
    let traps: u16 = TRAPS.iter().enumerate().map(may).sum();
    traps | REFUSING.iter().enumerate().map(refuses).sum::<u16>()
}

/// What a module's code tells of the traps on its own ([`Self::of_all`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModuleTraps {
    /// Of the handlers it writes out where it makes the proxy.
    own: u16,
    /// The names of the others.
    named: BTreeSet<String>,
    /// What each name is given may have.
    inits: BTreeMap<String, u16>,
}

impl ModuleTraps {
    pub(crate) fn of(m: &ast::Module) -> ModuleTraps {
        let mut found = Handlers::default();
        velt_syntax::visit::walk_module(m, &mut found);
        let none = Inits::default();
        let mut out = ModuleTraps::default();
        for mut h in found.handlers {
            while let ast::ExprKind::Paren(x) = &h.kind {
                h = x;
            }
            match &h.kind {
                ast::ExprKind::Ident(n) => drop(out.named.insert(n.name.to_string())),
                _ => out.own |= traps_of(h, &none),
            }
        }
        for (name, given) in found.inits {
            // As `may_trap` takes a name's.
            let of = |x: &&ast::Expr| match &x.kind {
                ast::ExprKind::Object(_) => traps_of(x, &none),
                _ => ANY_TRAP,
            };
            let bits = given.iter().map(of).fold(0, |all, b| all | b);
            out.inits.insert(name.to_string(), bits);
        }
        out
    }

    /// `FnCx::find_traps` of a program of these modules.
    pub(crate) fn of_all<'a>(all: impl Iterator<Item = &'a ModuleTraps> + Clone) -> u16 {
        let given = |name: &String| {
            let of = all.clone().filter_map(|m| m.inits.get(name));
            of.copied().reduce(|a, b| a | b).unwrap_or(ANY_TRAP)
        };
        (all.clone())
            .flat_map(|m| m.named.iter().map(given).chain([m.own]))
            .fold(0, |all, b| all | b)
    }
}

/// `h` without the conversions that keep its value (`Upcast`, `Cast`).
fn unconverted(mut h: &hir::Expr) -> &hir::Expr {
    while let hir::ExprKind::Upcast(x) | hir::ExprKind::Cast(x) = &h.kind {
        h = x;
    }
    h
}

/// The bits of [`traps_of`] for a handler of which nothing is known.
const ANY_TRAP: u16 = (1 << (TRAPS.len() + REFUSING.len())) - 1;

/// The traps an operation on a record or a typed proxy runs.
const TRAPS: [&str; 7] = [
    "get",
    "set",
    "has",
    "deleteProperty",
    "ownKeys",
    "getOwnPropertyDescriptor",
    "defineProperty",
];

/// May a proxy made with handler `e` have the trap `trap`? An object literal without the key has
/// none (`{}`, `{ apply(…) {…} }`), as has a name every declaration of which holds one and whose
/// members are never assigned (`inits`, by name: declarations and member assignments). Anything
/// else may.
pub(super) fn may_trap(
    e: &ast::Expr,
    trap: &str,
    inits: &rustc_hash::FxHashMap<&str, Vec<&ast::Expr>>,
) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) => may_trap(x, trap, inits),
        ast::ExprKind::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => {
                k.name == trap || crate::symbols::is_computed_key(k)
            }
            ast::ObjectProp::Method(f) => {
                f.sig.name.name == trap || crate::symbols::is_computed_key(&f.sig.name)
            }
            ast::ObjectProp::Spread(_) => true,
        }),
        ast::ExprKind::Ident(n) => match inits.get(n.name.as_str()) {
            Some(es) => es.iter().any(|x| match &x.kind {
                ast::ExprKind::Object(_) => may_trap(x, trap, inits),
                _ => true,
            }),
            None => true,
        },
        _ => true,
    }
}
