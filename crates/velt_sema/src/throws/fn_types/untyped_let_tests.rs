//! The site of a `let` without a type holding a promise (`Ctx::untyped_let_site`).

use velt_common::{FileId, Span};

use super::Portable;
use crate::ctx::{Ctx, ModuleScope};
use crate::hir::{Nothing, TyKind};

/// A `let p = cache.get(k)` (a `Promise<number> | undefined`) is a site in every check: in the
/// first, with nothing stored into it yet, and in a later one whose seeds hold what was, so what
/// is assigned to it in that check still reaches it (sigx's `render-core.ts:430`, where the
/// errors of the promises assigned arrive over several checks).
#[test]
fn a_let_of_a_promise_or_nothing_is_a_site_in_every_check() {
    let mut cx = Ctx::new(&[], 0);
    cx.scopes.push(ModuleScope::default());
    let at = Span::new(FileId(0), 10, 17);
    let (f64_, never) = (cx.ty.f64, cx.ty.never);
    let promise = cx.ty.intern(TyKind::Promise(f64_, never));
    let held = cx.ty.intern(TyKind::Option(promise, Nothing::Undefined));
    // The first check: the promise is the site, as written.
    assert_eq!(cx.untyped_let_site(held, at, 0), held);
    assert!(cx.fn_sites.sites.contains(&(at, promise)));
    // A later check, whose seeds hold a `null` rejection stored into it.
    cx.fn_sites.sites.clear();
    let null = Portable::Option(Box::new(Portable::Leaf(TyKind::Never)), Nothing::Null);
    cx.fn_sites.seeds.sites.insert(at, vec![null]);
    let t = cx.untyped_let_site(held, at, 0);
    let TyKind::Option(seeded, Nothing::Undefined) = *cx.ty.kind(t) else {
        panic!("a promise or nothing: {}", cx.display(t));
    };
    assert!(matches!(cx.ty.kind(seeded), TyKind::Promise(_, e) if *e != never));
    assert!(
        cx.fn_sites.sites.contains(&(at, seeded)),
        "the seeded promise is the site too"
    );
}
