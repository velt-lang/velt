//! The functions of std that a build has for the calls it makes in place of the program's: the
//! throwing twin of `Reflect.set` or of `x[k] = v` (velt_common `std_hooks::FAULT_VARIANTS`), called
//! where a `catch` takes its `TypeError`. The call it stands for is in the program's code, with the
//! same arguments, and what comes of them is found there: followed in the twin too, from parameters
//! nothing in the graph gives a value, each store in it would be one of any value in any object, in a
//! build alone (`velt check` has no twins).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::{FnInfo, FnKind};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E};
use crate::visit_ref;

/// The twins, and the functions of std that only they call: none that the compiler calls by itself (the
/// hook table's), and so none that those call.
pub(super) fn only_for_twins(cx: &Ctx) -> FxHashSet<DefId> {
    let twin = |d: &DefId| {
        let name = cx.try_fn(*d).map_or("", |f| f.name.as_str());
        name.ends_with("OrThrow")
            && (velt_common::std_hooks::FAULT_VARIANTS.iter()).any(|(_, twin)| *twin == name)
    };
    let live: Vec<DefId> = (crate::body::lazy_std::walked(cx, cx.defs.len()).into_iter())
        .map(|i| DefId(i as u32))
        .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(_))))
        .filter(|d| !is_std(cx, *d) || crate::body::lazy_std::is_live(cx, *d))
        .collect();
    let mut out: FxHashSet<DefId> = live.iter().copied().filter(twin).collect();
    if out.is_empty() {
        return out;
    }
    let mut uses = Uses::default();
    for &d in &live {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            visit_ref::exprs(&f.body.block, &mut |e: &Expr| uses.note(d, e));
        }
    }
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (caller, callee) in &uses.calls {
        let caller = uses.outermost(*caller);
        callers.entry(*callee).or_default().push(caller);
    }
    loop {
        let more: Vec<DefId> = (callers.iter())
            .filter(|(d, _)| !out.contains(d) && uses.is_only_called(cx, **d))
            .filter(|(d, by)| by.iter().all(|c| *c == **d || out.contains(c)))
            .map(|(d, _)| *d)
            .collect();
        if more.is_empty() {
            break;
        }
        out.extend(more);
    }
    let closures = (uses.made_in.keys()).filter(|c| out.contains(&uses.outermost(**c)));
    let closures: Vec<DefId> = closures.copied().collect();
    out.extend(closures);
    out
}

fn is_std(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|f| cx.scopes[f.module].is_std)
}

/// Who calls what, and how else a function may be reached.
#[derive(Default)]
struct Uses {
    /// Caller and callee.
    calls: Vec<(DefId, DefId)>,
    made_in: FxHashMap<DefId, DefId>,
    /// The functions used as values.
    values: FxHashSet<DefId>,
}

impl Uses {
    fn note(&mut self, of: DefId, e: &Expr) {
        match &e.kind {
            E::FnRef(d, _) => _ = self.values.insert(*d),
            E::Closure(c) => _ = self.made_in.insert(*c, of),
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => self.calls.push((of, *d)),
            _ => {}
        }
    }

    fn outermost(&self, mut d: DefId) -> DefId {
        while let Some(&p) = self.made_in.get(&d) {
            d = p;
        }
        d
    }

    /// Is `d` a function of std's that runs only where a call names it?
    fn is_only_called(&self, cx: &Ctx, d: DefId) -> bool {
        let Some(f) = cx.try_fn(d).filter(|_| is_std(cx, d)) else {
            return false;
        };
        // One in the hook table the compiler may call too, whoever else does.
        velt_common::std_hooks::find(&f.name).is_none()
            && !self.values.contains(&d)
            && named_alone(cx, f)
    }
}

/// Does a call of `f` name it? Not of a method, but a private one, and not of a static one whose class
/// is a value somewhere (`const r: any = Reflect; r.set(…)`).
pub(super) fn named_alone(cx: &Ctx, f: &FnInfo) -> bool {
    let (owner, name) = f.name.rsplit_once('.').unwrap_or(("", &f.name));
    match f.kind {
        FnKind::Free => true,
        FnKind::Static => {
            let mut values = cx
                .objects
                .class_values
                .iter()
                .filter_map(|v| cx.adt(v.0 .0));
            values.all(|a| a.name.rsplit("::").next() != owner.rsplit("::").next())
        }
        // By a key only std has, which the compiler calls none by.
        FnKind::Method => {
            use velt_common::std_key;
            let keys = [std_key!(proxy_receive), std_key!(proxy_define_property)];
            name.starts_with('#') || keys.contains(&name)
        }
        _ => false,
    }
}
