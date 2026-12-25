//! The labels of [`super`]'s errors: where a value leaves its task, and why it gets there.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, TyId, TyKind};

use super::graph::{Boundary, Why};
use super::types;

/// `d` with the label naming where a value leaves its task ([`reaches`]), and, when it crosses
/// because it was made a dynamic value, one at that conversion.
pub(in crate::ownership::local_async) fn with_why(
    cx: &Ctx,
    d: velt_common::Diagnostic,
    w: &Why,
) -> velt_common::Diagnostic {
    let d = d.with_label(w.span, reaches(cx, w));
    let d = match w.made_dyn {
        Some((at, Some(_))) => d.with_label(at, "made a dynamic value here"),
        Some((at, None)) => d.with_label(at, "thrown here, and caught as a dynamic value"),
        None => d,
    };
    let d = match given(cx, w) {
        Some(note) => d.with_note(note),
        None => d,
    };
    match w.field.and_then(|f| field_of(cx, f)) {
        Some((owner, field, ty)) => d.with_note(format!(
            "the field `{field}` of `{owner}` (`{ty}`) may hold any dynamic value: give it a type that says what it holds, or keep what the closure changes out of it, in a `shared(...)`"
        )),
        None => d,
    }
}

/// The note for a function that crosses only because std gave the program a value of a dynamic type
/// (`Why::given`): the variable that has it, and what helps.
pub(super) fn given(cx: &Ctx, w: &Why) -> Option<String> {
    let (d, l) = w.given?;
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    let local = f.body.locals.get(l.0 as usize)?;
    // One of the compiler's isn't written.
    if local.name.starts_with('<') || local.name.starts_with('#') {
        return None;
    }
    let name = &local.name;
    Some(format!(
        "`{name}` (`{}`) comes from std, and may hold any function the program made dynamic: if it holds no such function, give it a type that says what it holds (`number` or an interface in place of `any`)",
        cx.display(local.ty)
    ))
}

/// The type closure `c` captured the variable `name` with.
pub(super) fn capture_ty(cx: &Ctx, c: DefId, name: &str) -> Option<TyId> {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return None;
    };
    f.captures
        .iter()
        .map(|cap| &f.body.locals[cap.inner.0 as usize])
        .find(|l| l.name == name)
        .map(|l| l.ty)
}

/// A field's object type, name and type, to show.
fn field_of(cx: &Ctx, (d, i): (DefId, u32)) -> Option<(String, String, String)> {
    let DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
        return None;
    };
    let f = a.fields.get(i as usize)?;
    Some((a.name.clone(), f.name.clone(), cx.display(f.ty)))
}

/// The label naming where a non-local closure leaves its task.
pub(in crate::ownership::local_async) fn reaches(cx: &Ctx, w: &Why) -> String {
    let place = match w.boundary {
        // The `spawn` is in a library: the program's call hands the value to it.
        Boundary::Spawn if w.in_library => {
            "is passed here to a function that runs it on other threads"
        }
        Boundary::Spawn => "reaches `spawn` here",
        Boundary::Shared => "reaches `shared(...)` here",
        Boundary::Mutex => "is put in a `Mutex` here, which other threads may lock",
        Boundary::Channel => "is sent on a channel here",
        Boundary::Settle => "settles a promise here, which another task may await",
        Boundary::Install => "is installed on the workers here, and each worker runs its own copy",
    };
    // A holder of the closure's own kind (a function type the dynamic value was resolved to) says
    // nothing more than the closure itself.
    let via = w
        .via
        .filter(|&t| w.made_dyn.is_none() || !types::fn_like(cx, t));
    let holder = via.map(|t| {
        let shown = cx.display(t);
        let article = match shown.chars().next() {
            Some(c) if "AEIOUaeiou".contains(c) => "an",
            _ => "a",
        };
        format!("it is stored in {article} `{shown}`")
    });
    // Made dynamic (itself, or the holder it is stored in): a value of a dynamic type crosses at
    // the boundary, and may be this one (#2865).
    if let Some((_, t)) = w.made_dyn {
        let made = match t {
            Some(t) => format!("made a dynamic value (`{}`)", cx.display(t)),
            None => "thrown".to_string(),
        };
        let what = match holder {
            Some(h) => format!("{h}, {made}"),
            None => format!("it is {made}"),
        };
        // Any dynamic value may be in a field that holds some.
        if let Some((owner, field, _)) = w.field.and_then(|f| field_of(cx, f)) {
            return format!(
                "but {what}, which the field `{field}` of a `{owner}` may hold, and that {place}"
            );
        }
        return format!("but {what}, and a value of a dynamic type {place}");
    }
    match holder {
        Some(h) => format!("but {h}, which {place}"),
        None => format!("but it {place}"),
    }
}

/// The fix for a change to `name` of type `ty` that every call would make to its own copy.
pub(super) fn share_fix(cx: &Ctx, name: &str, ty: TyId) -> String {
    let rest = "or keep what changes in a `shared(...)` or an `Atomic`";
    if name == "this" {
        return format!(
            "share the object the method runs on (create it as `shared(new Mutex(…))` and change it with `.with(…)`), pass what the handler needs as values, {rest}"
        );
    }
    match cx.ty.kind(ty) {
        TyKind::Adt(..) => format!(
            "share the object, `const {name} = shared(new Mutex(new {}(…)))` changed with `{name}.with(…)`, {rest}",
            cx.display(ty)
        ),
        _ => format!(
            "share the value, `const {name} = shared(new Mutex(…))` changed with `{name}.with(…)`, {rest}"
        ),
    }
}

thread_local! { static LEFT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

/// TRACE, not for merging: what crosses as a dynamic value, or as a thrown one, and why, first ones
/// first (`VELT_CROSSING_TRACE`: how many lines each run of the pass prints).
pub(super) fn trace_start() {
    let n = std::env::var("VELT_CROSSING_TRACE")
        .ok()
        .and_then(|v| v.parse().ok());
    LEFT.with(|l| l.set(n.unwrap_or(0)));
    LINKS.with(|l| l.borrow_mut().clear());
    if n.is_some() {
        eprintln!("CROSSING ---- run");
    }
}

type Links =
    std::collections::HashMap<super::graph::Node, (super::graph::Node, TyId, bool, &'static str)>;
thread_local! { static LINKS: std::cell::RefCell<Links> = std::cell::RefCell::new(Links::default()); }

pub(super) fn link(g: &super::graph::Graph, m: usize, n: usize, error: bool, how: &'static str) {
    if LEFT.with(|l| l.get()) == 0 {
        return;
    }
    LINKS.with(|l| {
        let mut l = l.borrow_mut();
        let old = l.get(&g.nodes[m]).copied();
        if old.is_none_or(|o| o.2 && !error) {
            l.insert(g.nodes[m], (g.nodes[n], g.tys[n], error, how));
        }
    });
}

fn chain(cx: &Ctx, from: super::graph::Node) {
    use super::graph::Node as N;
    let mut at = from;
    for _ in 0..40 {
        let Some((n, t, error, how)) = LINKS.with(|l| l.borrow().get(&at).copied()) else {
            break;
        };
        let place = match n {
            N::Lit(d) | N::Local(d, _) | N::Ret(d) => cx.try_fn(d).map(|f| {
                let m = cx.modules.iter().find(|m| m.file == f.span.file);
                format!(
                    "{}@{}:{}",
                    f.name,
                    m.map_or("?", |m| m.path.as_str()),
                    f.span.lo
                )
            }),
            _ => None,
        };
        eprintln!(
            "CHAIN    flows{} into {n:?} `{}` in {} [{how}]",
            if error { " (errors)" } else { "" },
            cx.display(t),
            place.unwrap_or_default()
        );
        at = n;
    }
}

pub(super) fn trace(cx: &Ctx, what: &str, node: Option<(super::graph::Node, TyId)>, w: &Why) {
    if LEFT.with(|l| l.get()) == 0 {
        return;
    }
    LEFT.with(|l| l.set(l.get() - 1));
    let place = |s: velt_common::Span| {
        let m = cx.modules.iter().find(|m| m.file == s.file);
        format!("{}:{}..{}", m.map_or("?", |m| m.path.as_str()), s.lo, s.hi)
    };
    let owner = |d: DefId| {
        cx.try_fn(d)
            .map_or("?".into(), |f| format!("{}@{}", f.name, place(f.span)))
    };
    let start = node.map(|n| n.0);
    let node = node.map(|(n, t)| {
        use super::graph::Node as N;
        let o = match n {
            N::Lit(d) | N::Local(d, _) | N::Ret(d) => owner(d),
            _ => String::new(),
        };
        format!("node {n:?} `{}` in {o}", cx.display(t))
    });
    eprintln!(
        "CROSSING {what}{}: {} | at {} {:?} lib={} in_lib={} via={} made={} field={}",
        if w.error { " (errors)" } else { "" },
        node.unwrap_or_default(),
        place(w.span),
        w.boundary,
        w.library,
        w.in_library,
        w.via.map_or("-".into(), |t| cx.display(t)),
        w.made_dyn.map_or("-".into(), |(s, t)| format!(
            "{} {}",
            place(s),
            t.map_or("thrown".into(), |t| cx.display(t))
        )),
        w.field
            .and_then(|f| field_of(cx, f))
            .map_or("-".into(), |f| format!("{}.{}", f.0, f.1)),
    );
    if let (true, Some(n)) = (what.starts_with("DYNAMIC"), start) {
        chain(cx, n);
    }
}
