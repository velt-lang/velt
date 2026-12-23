//! Unit tests of the sites closures throw into.

use velt_common::{FileId, Span};

use crate::collect::fn_placeholder;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{TyId, TyKind, TyOp};

/// Two closures made at one span (a signature's adapters) throw into different sites; a
/// check without variables picks, from the sites earlier checks found for that span, the one
/// the closure's type is a value of: `(string) => number`, an instance of `(...args: A) =>
/// R`, not of `(ctx: number, ...args: number[]) => R` (#3033).
#[test]
fn a_closure_made_at_a_shared_span_throws_into_the_site_its_type_is_an_instance_of() {
    let mut cx = Ctx::new(&[], 0);
    let ty = &mut cx.ty;
    let (a, r) = (ty.intern(TyKind::Param(0)), ty.intern(TyKind::Param(1)));
    let (never, f64_, str_) = (ty.never, ty.f64, ty.str_);
    let numbers = ty.intern(TyKind::Array(f64_));
    let rest_site = ty.intern(TyKind::FnPtr {
        params: vec![a],
        ret: r,
        throws: never,
        rest: true,
    });
    let setup_site = ty.intern(TyKind::FnPtr {
        params: vec![f64_, numbers],
        ret: r,
        throws: never,
        rest: true,
    });
    let used = ty.intern(TyKind::FnPtr {
        params: vec![str_],
        ret: f64_,
        throws: never,
        rest: false,
    });
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (closures, setup, factory) = (at(0), at(100), at(200));
    cx.fn_sites.sites = vec![(setup, setup_site), (factory, rest_site)];
    (cx.fn_sites.seeds.closure_targets).insert(closures, vec![setup, factory]);
    assert_eq!(cx.earlier_closure_sites(closures, used), [factory]);
    // No earlier site for the span, or none the type is a value of: none.
    assert_eq!(cx.earlier_closure_sites(at(300), used), []);
    (cx.fn_sites.seeds.closure_targets).insert(closures, vec![setup]);
    assert_eq!(cx.earlier_closure_sites(closures, used), []);
}

/// Two sites written alike (`(...args: A) => R | Promise<R>` as an interface's call
/// signature and as its method's result): a conversion's adapter at their shared span, of
/// a type that is an instance of both, throws into both, since its type can't tell which is
/// its own (sigx's `ServerFnDataRef`, #4823). Only the first got its errors, and the other's
/// set never grew.
#[test]
fn an_adapter_of_sites_written_alike_throws_into_each_of_them() {
    let mut cx = Ctx::new(&[], 0);
    let ty = &mut cx.ty;
    let (a, r) = (ty.intern(TyKind::Param(0)), ty.intern(TyKind::Param(1)));
    let (never, f64_) = (ty.never, ty.f64);
    let written = ty.intern(TyKind::FnPtr {
        params: vec![a],
        ret: r,
        throws: never,
        rest: true,
    });
    let used = ty.intern(TyKind::FnPtr {
        params: vec![],
        ret: f64_,
        throws: never,
        rest: false,
    });
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (adapters, call, with_result) = (at(0), at(100), at(200));
    cx.fn_sites.sites = vec![(call, written), (with_result, written)];
    (cx.fn_sites.seeds.closure_targets).insert(adapters, vec![call, with_result]);
    assert_eq!(
        cx.earlier_closure_sites(adapters, used),
        [call, with_result]
    );
}

/// A method whose result is written with a type parameter rest (`with(o: Opts): (...args:
/// A) => R`): its adapter at `A = []` has type `(o: Opts) => () => number`, an instance of
/// the method's site one level in, and throws into it (sigx's `ServerFnDataRef.with`,
/// #4823). Only the outer function type's rest was matched, so it found no site.
#[test]
fn an_adapter_of_a_method_returning_a_rest_form_throws_into_its_site() {
    let mut cx = Ctx::new(&[], 0);
    let ty = &mut cx.ty;
    let (a, r) = (ty.intern(TyKind::Param(0)), ty.intern(TyKind::Param(1)));
    let (never, f64_, str_) = (ty.never, ty.f64, ty.str_);
    let mut fn_ty = |params: Vec<TyId>, ret: TyId, rest: bool| {
        ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest,
        })
    };
    let written = fn_ty(vec![a], r, true);
    let method = fn_ty(vec![str_], written, false);
    let instance = fn_ty(vec![], f64_, false);
    let used = fn_ty(vec![str_], instance, false);
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (adapter, with) = (at(0), at(100));
    cx.fn_sites.sites = vec![(with, method)];
    (cx.fn_sites.seeds.closure_targets).insert(adapter, vec![with]);
    assert_eq!(cx.earlier_closure_sites(adapter, used), [with]);
}

/// One closure made at a span (a conversion out of `any` to a function type) stands for
/// every site of that type: of the hooks written alike, the one whose set already grew has a
/// type of its own, and the closure throws into the others, not into the first hook that
/// matches by shape (#3041).
#[test]
fn a_closure_shared_by_sites_of_its_type_throws_into_each_of_them() {
    let mut cx = Ctx::new(&[], 0);
    let ty = &mut cx.ty;
    let (never, f64_, unit, grown_err) = (ty.never, ty.f64, ty.unit, ty.str_);
    let mut hook = |throws| {
        ty.intern(TyKind::FnPtr {
            params: vec![f64_],
            ret: unit,
            throws,
            rest: false,
        })
    };
    let (plain, grown) = (hook(never), hook(grown_err));
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (view, created, mounted, updated) = (at(0), at(100), at(200), at(300));
    cx.fn_sites.sites = vec![(created, grown), (mounted, plain), (updated, plain)];
    (cx.fn_sites.seeds.closure_targets).insert(view, vec![created, mounted, updated]);
    assert_eq!(cx.earlier_closure_sites(view, plain), [mounted, updated]);
    // Without a site of the type itself, the first the type is a value of, as before.
    cx.fn_sites.sites = vec![(created, grown)];
    assert_eq!(cx.earlier_closure_sites(view, plain), [created]);
}

/// A closure passed where a function type is written, of another type that TypeScript
/// accepts there (an optional parameter where the site's is required, any type where the
/// site has a type parameter, a result that is one member of the site's), throws into that
/// site, which an earlier check found it stored into: sigx's `setDefaultMount` closure and
/// `MountFn` (#3040). One the site's type doesn't take throws into none of them.
#[test]
fn a_closure_of_a_type_its_site_takes_throws_into_that_site() {
    let mut cx = Ctx::new(&[], 0);
    let ty = &mut cx.ty;
    let (never, unit, f64_, str_, bool_) = (ty.never, ty.unit, ty.f64, ty.str_, ty.bool_);
    let mut fn_ty = |params: Vec<TyId>, ret: TyId| {
        ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest: false,
        })
    };
    let unmount = fn_ty(vec![], unit);
    let (t0, ctx) = (cx.ty.intern(TyKind::Param(0)), f64_);
    let (maybe_unmount, maybe_ctx) = (cx.ty.option(unmount), cx.ty.option(ctx));
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (closure, mount_fn) = (at(0), at(100));
    let mut fn_ty = |params: Vec<TyId>, ret: TyId| {
        cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest: false,
        })
    };
    // `(element: string, container: C, ctx: Ctx) => (() => void) | null`
    let site = fn_ty(vec![str_, t0, ctx], maybe_unmount);
    // `(el: string, container: string, ctx?: Ctx) => () => void`
    let used = fn_ty(vec![str_, str_, maybe_ctx], unmount);
    // `(el: boolean, …)`: the site's `string` is no boolean.
    let other = fn_ty(vec![bool_, str_, maybe_ctx], unmount);
    // Fewer parameters than the site's: TypeScript takes it too.
    let fewer = fn_ty(vec![str_], unmount);
    // More parameters than the site's: a call through the site would leave one out.
    let more = fn_ty(vec![str_, str_, maybe_ctx, f64_], unmount);
    cx.fn_sites.sites = vec![(mount_fn, site)];
    (cx.fn_sites.seeds.closure_targets).insert(closure, vec![mount_fn]);
    assert_eq!(cx.earlier_closure_sites(closure, used), [mount_fn]);
    assert_eq!(cx.earlier_closure_sites(closure, fewer), [mount_fn]);
    assert_eq!(cx.earlier_closure_sites(closure, other), []);
    assert_eq!(cx.earlier_closure_sites(closure, more), []);
    // Only a site an earlier check found the closure stored into.
    assert_eq!(cx.earlier_closure_sites(at(200), used), []);
}

/// A closure made for an overload that is tried and not taken leaves no site for its span:
/// the closure of the overload taken is made there too, and in a check without variables what
/// it throws would go to the parameter type of the one tried (#5487). A site another closure
/// at the span throws into stays.
#[test]
fn a_site_of_an_undone_closure_is_not_a_target_of_its_span() {
    let mut cx = Ctx::new(&[], 0);
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (closures, tried, taken) = (at(0), at(100), at(200));
    cx.fn_sites.vars = vec![tried, taken];
    let mut site = |n: u32| {
        let throws = cx.ty.intern(TyKind::Op(TyOp::ErrSite(n), vec![]));
        let ret = cx.ty.str_;
        Some(cx.ty.intern(TyKind::FnPtr {
            params: vec![],
            ret,
            throws,
            rest: false,
        }))
    };
    let (tried_ty, taken_ty) = (site(0), site(1));
    let mut closure = || {
        let info = fn_placeholder(String::new(), closures, closures, 0, FnKind::Closure, None);
        cx.alloc_def(closures, DefInfo::Fn(Box::new(info)))
    };
    let (a, b, c) = (closure(), closure(), closure());
    cx.note_closure_def(a, tried_ty);
    cx.note_closure_def(b, tried_ty);
    cx.forget_closure_def(a);
    let targets = |cx: &Ctx| cx.fn_sites.found.closure_targets.get(&closures).cloned();
    assert_eq!(targets(&cx), Some(vec![tried]), "`b` still throws into it");
    cx.forget_closure_def(b);
    assert_eq!(targets(&cx), None);
    cx.note_closure_def(a, taken_ty);
    cx.note_closure_def(c, taken_ty);
    cx.forget_closure_def(c);
    assert_eq!(targets(&cx), Some(vec![taken]));
}

/// The closures calling an `any` as each function type a write through `any` may convert to are
/// at one span (`dynamic_write_views`). What one throws goes to the sites of its own type, not to
/// a generic site another of them was stored into that only looks like it: `(x: T) => void` with
/// errors, beside `(f: () => void) => void` (#5615).
#[test]
fn a_closure_calling_an_any_throws_into_the_sites_of_its_own_type() {
    let mut cx = Ctx::new(&[], 0);
    let ty = &mut cx.ty;
    let (never, unit, err) = (ty.never, ty.unit, ty.str_);
    let mut takes = |param: TyId, throws: TyId| {
        ty.intern(TyKind::FnPtr {
            params: vec![param],
            ret: unit,
            throws,
            rest: false,
        })
    };
    let hook = takes(unit, never);
    let (plain, grown) = (takes(hook, never), takes(hook, err));
    let t = cx.ty.intern(TyKind::Param(0));
    let mut takes = |throws: TyId| {
        cx.ty.intern(TyKind::FnPtr {
            params: vec![t],
            ret: unit,
            throws,
            rest: false,
        })
    };
    let (topic, quiet_topic) = (takes(err), takes(never));
    let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
    let (subs, mounted, created, loud) = (at(100), at(200), at(300), at(400));
    cx.fn_sites.sites = vec![(subs, topic), (mounted, plain), (created, plain)];
    assert_eq!(cx.sites_beside(&[subs], plain), [mounted, created]);
    // An earlier check found one of its own: that one, as before.
    assert!(cx.sites_beside(&[subs, mounted], plain).is_empty());
    // Of two sites written alike, one that takes a function that throws has a type of its own.
    cx.fn_sites.sites = vec![(subs, topic), (mounted, plain), (loud, grown)];
    assert_eq!(cx.sites_beside(&[subs], plain), [mounted]);
    assert_eq!(cx.sites_beside(&[subs], grown), [subs, loud]);
    // A type inferred from a literal, no site's: it takes no errors of a site it only looks like.
    assert!(!cx.instance_with_errors(topic, plain));
    assert!(cx.instance_with_errors(topic, grown));
    assert!(cx.instance_with_errors(quiet_topic, plain));
}
