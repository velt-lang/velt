//! For measuring only (`VELT_SEMA_EDGE`): what the program hands to the libraries' functions, as the passes
//! that go up the calls see it, as sets of lines by name and type; and how many lines are others than in the
//! first reload.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use rustc_hash::FxHashSet;

use super::tables::Tables;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::visit_ref::{self, Visit};

type Lines = BTreeMap<&'static str, BTreeSet<String>>;

static FIRST: Mutex<Option<Lines>> = Mutex::new(None);

fn library(cx: &Ctx, d: DefId) -> bool {
    let module = match &cx.info[d.0 as usize] {
        crate::defs::DefInfo::Fn(f) => f.module,
        crate::defs::DefInfo::Adt(a) => a.module,
        crate::defs::DefInfo::Iface(a) => a.module,
        _ => return false,
    };
    let s = &cx.scopes[module];
    s.is_std || s.is_library
}

/// The function types called through in a body.
struct Through<'a, 'm>(&'a Ctx<'m>, FxHashSet<TyId>);

impl Visit for Through<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Call {
            callee: Callee::Indirect(c),
            ..
        } = &e.kind
        {
            let mut t = c.ty;
            while let TyKind::Option(x, _) = self.0.ty.kind(t) {
                t = *x;
            }
            self.1.insert(t);
        }
    }
}

/// What a caller that knows no more of `d` than its type goes by.
fn facts(cx: &Ctx, tables: &Tables, d: DefId, finest: bool) -> String {
    let f = cx.fn_info(d);
    let modes: Vec<_> = match &cx.defs[d.0 as usize] {
        Some(Def::Fn(def)) => (def.params.iter().skip(def.captures.len()))
            .map(|p| p.mode)
            .collect(),
        _ => vec![],
    };
    let changes = match &cx.defs[d.0 as usize] {
        Some(Def::Fn(def)) => {
            (def.captures.iter()).any(|c| c.mode == crate::hir::PassMode::BorrowMut)
        }
        _ => false,
    };
    let stores = tables.stores.of_fn(d);
    let known = stores.is_some();
    let some = stores.is_some_and(|p| !p.is_empty());
    let mut out = format!(
        "runs {} writes {} known {known} replaces {some} changes {changes} caps {} params {:x} {modes:?} async {} throws {}",
        cx.runs_code.contains(&d),
        cx.reaches_writes.contains(&d),
        f.written_captures != 0,
        f.written_params,
        f.is_async,
        f.throws.map_or("nothing".to_string(), |t| cx.display(t)),
    );
    if finest {
        out += &format!(" paths {stores:?} captures {:x}", f.written_captures);
    }
    out
}

fn lines(cx: &Ctx, tables: &Tables, proxies: bool) -> Lines {
    let mut out = Lines::new();
    let fns: Vec<DefId> = cx.unit_fns();
    let mut through = Through(cx, FxHashSet::default());
    let mut own = vec![];
    for &d in &fns {
        match (library(cx, d), &cx.defs[d.0 as usize]) {
            (true, Some(Def::Fn(f))) => visit_ref::block(&f.body.block, &mut through),
            (false, Some(Def::Fn(_))) => own.push(d),
            _ => {}
        }
    }
    let called: BTreeSet<TyId> = through.1.iter().copied().collect();
    let mut put = |what, line: String| {
        out.entry(what).or_default().insert(line);
    };
    let values: FxHashSet<DefId> = tables.stores.values.iter().copied().collect();
    for &d in own.iter().filter(|d| values.contains(d)) {
        let (coarse, fine) = (facts(cx, tables, d, false), facts(cx, tables, d, true));
        for &t in &called {
            let TyKind::FnPtr { params, ret, .. } = cx.ty.kind(t) else {
                continue;
            };
            if super::fitting::fits(cx, d, params, *ret) {
                put(
                    "A values, by the type called",
                    format!("{}: {coarse}", cx.display(t)),
                );
                put("A values, with paths", format!("{}: {fine}", cx.display(t)));
            }
        }
    }
    // Methods of the program that a library's call may run.
    let is_own: FxHashSet<DefId> = own.iter().copied().collect();
    for (class, slot, methods) in tables.stores.slots() {
        if library(cx, class) {
            for m in methods.iter().filter(|m| is_own.contains(m)) {
                let of = &cx.adt(class).map_or(String::new(), |a| a.name.clone());
                put(
                    "D overrides",
                    format!("{of} {slot}: {}", facts(cx, tables, *m, false)),
                );
            }
        }
    }
    for i in cx.impls.iter().filter(|i| library(cx, i.iface)) {
        for (k, m) in i
            .methods
            .iter()
            .enumerate()
            .filter(|(_, m)| is_own.contains(m))
        {
            let of = crate::kept_rules::name(cx, i.iface.0 as usize);
            put(
                "D implementers",
                format!("{of} {k}: {}", facts(cx, tables, *m, false)),
            );
        }
    }
    let mut classes = |what, of: &FxHashSet<DefId>| {
        for d in of.iter().filter(|d| library(cx, **d)) {
            let name = crate::kept_rules::name(cx, d.0 as usize);
            put(what, format!("{name} {}", d.0));
        }
    };
    classes("H classes with a hook", &cx.hooked_classes);
    classes("H classes written", &tables.written.classes);
    classes("H classes replaced below", tables.replaced.classes());
    let fields: BTreeSet<_> = (tables.replaced.fields().iter())
        .filter(|(d, _)| library(cx, *d))
        .map(|(d, k)| format!("{} {k}", d.0))
        .collect();
    out.insert("H fields replaced", fields);
    let mut flags = BTreeSet::new();
    flags.insert(tables.written.flags(cx));
    flags.insert(format!("proxies {proxies}"));
    flags.insert(format!("undefined {}", cx.writes_undefined));
    flags.insert(format!(
        "by name {}",
        crate::glue_reach::members_by_name(cx)
    ));
    out.insert("G flags", flags);
    // The libraries' own answers of these tables, which the above made.
    let mut answers = BTreeSet::new();
    for &d in fns.iter().filter(|d| library(cx, **d)) {
        let said = (
            cx.runs_code.contains(&d),
            cx.reaches_writes.contains(&d),
            tables.stores.of_fn(d),
        );
        answers.insert(format!("{} {} {said:?}", d.0, cx.fn_info(d).name));
    }
    out.insert("OUT stores, runs, writes", answers);
    out
}

/// Says how what the program gives differs from the first reload's.
pub(crate) fn say(cx: &Ctx, way: &str) {
    if std::env::var_os("VELT_SEMA_EDGE").is_none() {
        return;
    }
    eprintln!("velt-sema: EDGE way: {way}");
    if way == "cold" || way == "kept" {
        *FIRST.lock().unwrap() = None;
        return;
    }
    let mut copy = Box::new(cx.clone());
    let tables = Tables::found(&mut copy);
    let proxies = copy.program_constructs_proxies();
    let now = lines(&copy, &tables, proxies);
    let mut first = FIRST.lock().unwrap();
    let Some(was) = &*first else {
        for (what, of) in &now {
            eprintln!("velt-sema: EDGE first: {what}: {} lines", of.len());
        }
        *first = Some(now);
        return;
    };
    let none = BTreeSet::new();
    let names: BTreeSet<_> = was.keys().chain(now.keys()).copied().collect();
    let mut same = true;
    for what in names {
        let (a, b) = (
            was.get(what).unwrap_or(&none),
            now.get(what).unwrap_or(&none),
        );
        let (gone, new): (Vec<_>, Vec<_>) = (a.difference(b).collect(), b.difference(a).collect());
        if gone.is_empty() && new.is_empty() {
            continue;
        }
        same = false;
        eprintln!(
            "velt-sema: EDGE other: {what}: {} gone {} new of {}",
            gone.len(),
            new.len(),
            a.len()
        );
        for (sign, of) in [("-", &gone), ("+", &new)] {
            for l in of.iter().take(3) {
                let l: String = l.chars().take(400).collect();
                eprintln!("velt-sema: EDGE   {sign} {l}");
            }
        }
    }
    if same {
        eprintln!("velt-sema: EDGE the same");
    }
}
