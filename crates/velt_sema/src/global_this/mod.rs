//! `globalThis` as a typed property bag (#922): `(globalThis as { K?: T }).K` reads and writes a
//! process global, as in Node, built on module state (#76). Before the declarations are
//! collected, each property of `globalThis` a program uses becomes a module-level
//! `let globalThis.K: T["K"] | undefined = undefined;` (a name no source can spell), declared in
//! the module of the first site that asserts a type for it and visible from every module
//! ([`declare`]); its slot is initialized before every other (`module_state::order`), as the
//! property exists before any module runs. Every site then reads or writes that variable:
//!
//! - `(globalThis as T).K` and `(globalThis as T)[KEY]`, with `KEY` a string literal or a string
//!   constant (of the module or imported), or a constant `Symbol.for("k")`, whose property's key
//!   is `[Symbol.for("k")]` (one symbol for the process; through `Record<symbol, V>` it is a
//!   `V | undefined`);
//! - the same through a `const g = globalThis as T;` (the constant stands for `globalThis`);
//! - `globalThis.K` and `globalThis[KEY]` without an assertion (or asserted `any` or
//!   `unknown`), when another site asserts `K`'s type;
//! - `(globalThis as T)[k]` with `k` a variable, when `T` lists a fixed set of keys (an object
//!   type, or a mapped type over a union of string literals, `{ [K in "a" | "b"]?: V }`, also
//!   through the module's type aliases): `k === "a" ? <a> : k === "b" ? <b> : undefined`
//!   (and `Object.defineProperty(g, k, d)` an `if` over the keys);
//! - `Object.defineProperty(globalThis, "K", { value, ... })`, which assigns it
//!   (`body::expr::object_define`). A property only ever defined, never read or assigned,
//!   needs no type: nothing in the program can see it, so the call only evaluates `value`.
//!
//! A property no site asserts a type for has the type a `declare global { var K: T }` gives it
//! (`T | undefined`; the loader passes it as an item, a type alias named `globalThis.K`).
//!
//! The asserted type at each site must give `K` the same type ([`check_sites`]). A Node global
//! Velt has (`globalThis.setTimeout`) is that global. Programs that don't name `globalThis` are
//! not rewritten.

mod keys;
mod walk;

pub(crate) use keys::{const_key, names_global};

pub(crate) use walk::{DEFINE_KEY_CHECK, DELETE_KEY_CHECK, KEY_CHECK};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::hir::DefId;
use crate::resolve::TyEnv;
use crate::SourceModule;

/// The prefix of the variable standing for a property of `globalThis`.
pub(crate) const PREFIX: &str = "globalThis.";

/// The prefix of the name standing for a Node global read through `globalThis` where a local
/// of the global's name is visible (`const Symbol = …; globalThis.Symbol(d)`, #1605): it names
/// the prelude's item, which no local or module item hides (`Ctx::lookup_item`).
pub(crate) const GLOBAL_READ: &str = "globalThis:";

/// The global an identifier spells: `name` itself, or `X` for the name a global read through
/// `globalThis` gets where a local `X` is visible (`GLOBAL_READ`). Every check that knows a
/// global by its name compares this, so `globalThis.X` past a local works wherever `X` does.
/// A check that `X` isn't shadowed keeps asking about `name` itself, which no local has.
pub(crate) fn global_spelling(name: &str) -> &str {
    name.strip_prefix(GLOBAL_READ).unwrap_or(name)
}

/// One place a program uses a property of `globalThis`.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    pub module: usize,
    pub key: String,
    /// The type asserted for `globalThis` there (`None`: none, or `any` / `unknown`).
    pub ty: Option<ast::TypeExpr>,
    pub span: Span,
    /// The site is assigned (`=`, a compound assignment, `++`), not through `defineProperty`.
    pub written: bool,
    /// The site is an `Object.defineProperty` call.
    pub defined: bool,
}

/// The properties of `globalThis` a program uses.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlobalProps {
    pub sites: Vec<Site>,
    /// Each property's variable, once declared ([`declare`]).
    pub slots: FxHashMap<String, DefId>,
    /// The module each property's variable is declared in.
    homes: FxHashMap<String, usize>,
    /// The `writable` and `configurable` the first `defineProperty` of each key gives, and
    /// where (`body::expr::object_define`).
    pub defined: FxHashMap<String, (bool, bool, Span)>,
    /// Properties the program only defines (`Object.defineProperty`), with no type: no site
    /// reads them, so a definition only evaluates its value.
    pub write_only: FxHashSet<String>,
}

impl GlobalProps {
    /// With each module `m` as `at(m)` (`units::remap_module_facts`); a site whose module `at`
    /// drops is dropped.
    pub(crate) fn remap(&mut self, at: &dyn Fn(usize) -> Option<usize>) {
        self.sites
            .retain_mut(|s| at(s.module).map(|m| s.module = m).is_some());
        self.homes.retain(|_, m| at(*m).map(|n| *m = n).is_some());
    }

    /// Does the program use none?
    pub(crate) fn is_empty(&self) -> bool {
        self.sites.is_empty() && self.defined.is_empty() && self.write_only.is_empty()
    }

    /// Is `d` the variable of a property of `globalThis`?
    pub(crate) fn is_slot(&self, d: DefId) -> bool {
        self.slots.values().any(|&s| s == d)
    }

    /// The first place the program assigns property `key` directly.
    pub(crate) fn direct_write(&self, key: &str) -> Option<Span> {
        self.sites
            .iter()
            .find(|s| s.written && s.key == key)
            .map(|s| s.span)
    }
}

/// The variable standing for property `key` of `globalThis`.
pub(crate) fn slot_name(key: &str) -> String {
    format!("{PREFIX}{key}")
}

/// The sites of `modules` (the program's own; std uses none), the diagnostics of the rewrite,
/// and the modules rewritten (`None`: no module names `globalThis`).
pub(crate) fn rewrite(
    modules: &[SourceModule],
    looks: &crate::to_rewrite::Looks,
) -> (GlobalProps, Vec<Diagnostic>, Option<Vec<SourceModule>>) {
    let mut props = GlobalProps::default();
    let mut diags = vec![];
    let look = looks.of("look: global_this", modules);
    let names =
        |i: usize, m: &SourceModule| !m.is_std && look[i].global_this && keys::mentions(&m.ast);
    let typed = |m: &SourceModule| m.ast.items.iter().any(|i| declared_type(i).is_some());
    // Each module scanned on its own (`crate::par`).
    let scanned = crate::kept_scans::each("global_this", modules, |i, m| (names(i, m), typed(m)));
    if !scanned.iter().any(|s| s.0 || s.1) {
        return (props, diags, None);
    }
    let consts = crate::kept_scans::each("global_this: constants", modules, |_, m| {
        keys::string_consts(&m.ast)
    });
    let by_path = keys::by_path(modules);
    let mut out = modules.to_vec();
    // The types of `declare global { var K: T }`, which the loader gives as type aliases.
    let mut globals: FxHashMap<String, (usize, ast::TypeExpr)> = FxHashMap::default();
    for (i, m) in out.iter().enumerate().filter(|&(i, _)| scanned[i].1) {
        for (k, t) in m.ast.items.iter().filter_map(declared_type) {
            globals.entry(k.to_string()).or_insert((i, t.clone()));
        }
    }
    let told = (0..out.len()).filter(|&i| scanned[i].1).map(|i| (i, ()));
    crate::kept_scans::change("global_this: types", &mut out, told.collect(), |ast, ()| {
        ast.items.retain(|i| declared_type(i).is_none());
    });
    let work: Vec<_> = (out.iter().enumerate())
        .filter(|&(i, _)| scanned[i].0)
        .map(|(i, m)| (i, m, keys::visible_consts(m, &by_path, &consts, i)))
        .collect();
    let walked = crate::kept_scans::map("global_this: walk", &work, |(i, m, keys)| {
        let aliases = keys::type_aliases(&m.ast);
        let mut w = walk::Walk::new(*i, keys, &aliases);
        let mut ast = (*m.ast).clone();
        w.module_items(&mut ast);
        let (sites, diags) = (std::mem::take(&mut w.sites), std::mem::take(&mut w.diags));
        (m.with_ast(ast), sites, diags)
    });
    let at: Vec<usize> = work.iter().map(|w| w.0).collect();
    for (i, w) in at.into_iter().zip(&walked) {
        out[i] = w.0.clone();
        props.sites.extend(w.1.iter().cloned());
        diags.extend(w.2.iter().cloned());
    }
    // A property is declared where its type is first asserted; a property no site asserts a
    // type for has none.
    let mut declared: Vec<(usize, String, ast::TypeExpr, Span)> = vec![];
    for s in &props.sites {
        if props.homes.contains_key(&s.key) {
            continue;
        }
        if let Some(t) = &s.ty {
            props.homes.insert(s.key.clone(), s.module);
            declared.push((
                s.module,
                s.key.clone(),
                member_type(&s.key, t.clone()),
                s.span,
            ));
        }
    }
    // A property no site asserts a type for has the type a `declare global` gives it.
    for s in &props.sites {
        if props.homes.contains_key(&s.key) {
            continue;
        }
        if let Some((m, t)) = globals.get(&s.key) {
            props.homes.insert(s.key.clone(), *m);
            declared.push((*m, s.key.clone(), maybe_undefined(t.clone()), t.span));
        }
    }
    let mut untyped = FxHashSet::default();
    for s in props
        .sites
        .iter()
        .filter(|s| !props.homes.contains_key(&s.key))
    {
        let key = &s.key;
        if props.sites.iter().all(|o| o.key != *key || o.defined) {
            props.write_only.insert(key.clone());
            continue;
        }
        if untyped.insert(s.key.clone()) {
            diags.push(
                Diagnostic::error(
                    format!("`globalThis.{}` has no type: no site asserts one", s.key),
                    s.span,
                )
                .with_note(format!(
                    "Velt keeps the properties of `globalThis` as typed variables: assert the type where it is used, as in `(globalThis as {{ {}?: T }}).{}`",
                    s.key, s.key
                )),
            );
        }
    }
    let mut slots: std::collections::BTreeMap<usize, Vec<_>> = Default::default();
    for (m, key, ty, span) in declared {
        slots.entry(m).or_default().push((key, ty, span));
    }
    let told = slots.into_iter().collect();
    crate::kept_scans::change("global_this: slots", &mut out, told, |ast, slots| {
        let slots = slots.iter().cloned();
        (ast.items).extend(slots.map(|(key, ty, span)| slot_item(&key, ty, span)));
    });
    (props, diags, Some(out))
}

/// The key and type of a `declare global { var K: T }` the loader gave as an item.
fn declared_type(item: &ast::Item) -> Option<(&str, &ast::TypeExpr)> {
    match &item.kind {
        ast::ItemKind::TypeAlias(a) => Some((a.name.name.strip_prefix(PREFIX)?, &a.ty)),
        _ => None,
    }
}

/// `let globalThis.K: ty = undefined;` (`ty`: `T["K"] | undefined`).
fn slot_item(key: &str, ty: ast::TypeExpr, span: Span) -> ast::Item {
    let decl = ast::VarDecl {
        kind: ast::VarKind::Let,
        pattern: ast::Pattern {
            id: ast::NodeId(u32::MAX),
            kind: ast::PatternKind::Ident(ast::Ident {
                name: slot_name(key),
                span,
            }),
            span,
        },
        ty: Some(Box::new(ty)),
        init: Some(ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Undefined),
            span,
        }),
        span,
        c_const: false,
        c_global: None,
    };
    ast::Item {
        kind: ast::ItemKind::Var(decl),
        exported: false,
        span,
    }
}

/// `t | undefined`: a property declared `t`, which may be unset.
fn maybe_undefined(t: ast::TypeExpr) -> ast::TypeExpr {
    let span = t.span;
    let undefined = ast::TypeExpr {
        kind: ast::TypeExprKind::Undefined,
        span,
    };
    ast::TypeExpr {
        kind: ast::TypeExprKind::Union(vec![t, undefined]),
        span,
    }
}

/// `T["K"] | undefined`: property `key` of the asserted type `t`, which may be unset. For a
/// symbol key of a `Record<symbol, V>` (`globalThis as Record<symbol, V>`), `V | undefined`.
fn member_type(key: &str, t: ast::TypeExpr) -> ast::TypeExpr {
    if keys::is_symbol_key(key) {
        if let ast::TypeExprKind::Named { path, args } = &t.kind {
            let symbol = |k: &ast::TypeExpr| matches!(&k.kind, ast::TypeExprKind::Named { path, args } if args.is_empty() && path.len() == 1 && path[0].name == "symbol");
            if let ([p], [k, v]) = (path.as_slice(), args.as_slice()) {
                if p.name == "Record" && symbol(k) {
                    return maybe_undefined(v.clone());
                }
            }
        }
    }
    let span = t.span;
    let key = ast::TypeExpr {
        kind: ast::TypeExprKind::Literal(ast::SignedLit {
            lit: ast::Lit::Str(key.to_string()),
            negative: false,
        }),
        span,
    };
    let member = ast::TypeExpr {
        kind: ast::TypeExprKind::Indexed {
            object: Box::new(t),
            key: Box::new(key),
        },
        span,
    };
    let undefined = ast::TypeExpr {
        kind: ast::TypeExprKind::Undefined,
        span,
    };
    ast::TypeExpr {
        kind: ast::TypeExprKind::Union(vec![member, undefined]),
        span,
    }
}

/// Make each property's variable visible from every module (after the declarations are
/// collected).
pub(crate) fn declare(cx: &mut Ctx) {
    let homes: Vec<(String, usize)> = (cx.global_props.homes.iter())
        .map(|(k, m)| (k.clone(), *m))
        .collect();
    for (key, home) in homes {
        let name = slot_name(&key);
        let Some(Item::Def(d)) = cx.scopes[home].items.get(&name).copied() else {
            continue;
        };
        cx.prelude.insert(name, Item::Def(d));
        cx.global_props.slots.insert(key, d);
    }
}

/// The asserted type at each site must give its property the type of the property's variable
/// (after the bodies are checked, so every variable has its type).
pub(crate) fn check_sites(cx: &mut Ctx) {
    let sites = std::mem::take(&mut cx.global_props.sites);
    let mut first: FxHashMap<&str, Span> = FxHashMap::default();
    for s in &sites {
        let Some(t) = &s.ty else { continue };
        let Some(&d) = cx.global_props.slots.get(&s.key) else {
            continue;
        };
        // The site that declares the variable gave it its type.
        let Some(&home) = first.get(s.key.as_str()) else {
            first.insert(&s.key, s.span);
            continue;
        };
        crate::body::ensure_global(cx, d);
        let Some(declared) = cx.global(d).map(|g| g.ty) else {
            continue;
        };
        let here = cx.resolve_type(&member_type(&s.key, t.clone()), &TyEnv::new(s.module, &[]));
        if here == declared || cx.ty.has_error(here) || cx.ty.has_error(declared) {
            continue;
        }
        let (a, b) = (cx.display(here), cx.display(declared));
        cx.error(
            Diagnostic::error(
                format!("`globalThis.{}` is `{a}` here, but `{b}` where it is first asserted", s.key),
                s.span,
            )
            .with_label(home, format!("`{b}` here"))
            .with_note("a property of `globalThis` is one variable for the whole program: every assertion must give it the same type"),
        );
    }
    cx.global_props.sites = sites;
}

/// Drop the errors reported inside a site whose key was wrong, but the key's own. A read of a
/// global a local hides (`GLOBAL_READ`) is named by the global's own name in every message.
pub(crate) fn drop_site_errors(cx: &mut Ctx) {
    for d in &mut cx.diags {
        if d.message.contains(GLOBAL_READ) {
            d.message = d.message.replace(GLOBAL_READ, "");
        }
        for text in d
            .notes
            .iter_mut()
            .chain(d.labels.iter_mut().map(|l| &mut l.message))
        {
            if text.contains(GLOBAL_READ) {
                *text = text.replace(GLOBAL_READ, "");
            }
        }
    }
    if cx.global_props.sites.is_empty() {
        return;
    }
    // The branches of a variable key's chain check the same source once per key: one error
    // per place and message.
    let mut seen = FxHashSet::default();
    cx.diags.retain(|d| {
        let at = d.labels.first().map(|l| l.span);
        !d.is_error() || at.is_none() || seen.insert((at, d.message.clone()))
    });
    if cx.bad_key_sites.is_empty() {
        return;
    }
    let sites = std::mem::take(&mut cx.bad_key_sites);
    cx.diags.retain(|d| {
        let Some(at) = d.labels.first().map(|l| l.span) else {
            return true;
        };
        !d.is_error()
            || !sites.iter().any(|(site, key)| {
                at != *key && at.file == site.file && at.lo >= site.lo && at.hi <= site.hi
            })
    });
}
