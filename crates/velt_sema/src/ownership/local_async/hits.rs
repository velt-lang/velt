//! The crossing values of a generic type, resolved by what the type is in its function's
//! instantiations.

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

use super::graph::{Graph, Node, Why};
use super::instances::{class_insts, instances, method_class};
use super::{as_error, outermost, types, Propagation};

/// The crossing values of a generic type found since `done` (`Graph::wild`, `Graph::generic_roots`):
/// each carries
/// what its type is in the instantiations of its function, a crossing type for the heap rule
/// (a closure in `Job[]` or `Box<Job>` too). The type in an instantiation that is unknown (no
/// call gives the type arguments) stays generic, and the parameter may carry any closure.
pub(super) fn resolve_hits(cx: &mut Ctx, g: &Graph, p: &mut Propagation, done: &mut usize) {
    while let Some(&(f, ty, w)) = p.hits.get(*done) {
        *done += 1;
        // A method a dispatched call may reach has instantiations no direct call shows (a
        // `Runner<FnTask>` holding an `Sp<FnTask>`). Its class's type parameters are what every
        // `new` of the class, and every subclass's `extends`, gives them ([`class_insts`]); its own
        // type parameters (`run<U>`), which a dispatched call may give anything, and a class whose
        // objects come from nowhere the graph shows, let the value carry any closure.
        let owner = outermost(g, f);
        if g.dispatched.binary_search_by_key(&owner.0, |d| d.0).is_ok() {
            let insts = match method_class(cx, owner) {
                Some((_, own)) if types::mentions_param_from(cx, ty, own) => None,
                Some((class, _)) => class_insts(cx, g, class),
                None => None,
            };
            match insts {
                Some(sites) => {
                    for (caller, targs) in sites {
                        let t = cx.subst(ty, &targs);
                        for t in instances(cx, g, caller, t) {
                            push_instance(cx, p, t, w);
                        }
                    }
                    continue;
                }
                None => p.push_wild(w),
            }
        }
        for t in instances(cx, g, f, ty) {
            push_instance(cx, p, t, w);
        }
    }
    // Types that can't be for some type argument (`keyof void`) are errors where the program has them.
    let told = cx.diags.len();
    for (f, ty, w) in std::mem::take(&mut p.generic) {
        let types = match p.all_calls.known(cx, g, f) {
            true => instances(cx, g, f, ty),
            false => vec![ty],
        };
        // Where a call doesn't tell, the type as it is written, whose parameters match anything: nor
        // does one that gives an `any` (a generic function called through one, `(f as any)(x)`).
        let untold = |&t: &TyId| types::mentions_param(cx, t) || types::mentions_dynamic(cx, t);
        match types.iter().any(untold) {
            true => p.roots.push((ty, w)),
            false => p.roots.extend(types.into_iter().map(|t| (t, w))),
        }
    }
    cx.diags.truncate(told);
}

impl Propagation {
    /// The type of crossing node `n`, which is no function of known origin, crosses with it.
    ///
    /// A local of a generic type holds what its function is called with, and nothing in one the
    /// program never calls: a package's function for the program's callbacks, which makes a closure that C
    /// calls and keeps `fn: (...args: P) => R` in it, took every closure of every package
    /// across, called or not.
    pub(super) fn cross_type(&mut self, cx: &Ctx, g: &Graph, n: usize, w: Why) {
        let ty = g.tys[n];
        let generic = match g.nodes[n] {
            Node::Lit(_) => return,
            Node::Local(d, _) | Node::Ret(d) if g.wild.binary_search(&n).is_ok() => d,
            _ => return self.roots.push((ty, w)),
        };
        // Only a value of unknown origin (a read, or what one fed) or fed by std (`Graph::std_fed`):
        // one the program's own flow feeds, such as a parameter of a function it calls, crosses
        // where its values come from instead.
        if g.unknown[n] || g.std_fed.binary_search(&n).is_ok() {
            self.hits.push((generic, ty, w));
        }
        // A bare type parameter says nothing of what it holds: that crosses where it comes from.
        match cx.ty.kind(ty) {
            TyKind::Param(_) => self.roots.push((ty, w)),
            _ => self.generic.push((generic, ty, w)),
        }
    }
}

/// What a crossing value of type `t` (an instantiation of a generic one) carries: `t` itself,
/// for the heap rule, any closure when `t` is still generic, and what the program made dynamic
/// when `t` mentions a dynamic type.
fn push_instance(cx: &Ctx, p: &mut Propagation, t: TyId, w: Why) {
    let Some(w) = as_error::at_type(cx, t, w) else {
        return;
    };
    if types::throws_dynamic(cx, t) {
        p.thrown.push(w);
    }
    // A type parameter may hold any closure; a dynamic type (`unknown`, `any`, `object`,
    // `Function`) what the program made dynamic (#2865: `keepAndSpawn<unknown>(job)`).
    if types::mentions_param(cx, t) && types::fn_like(cx, t) {
        // A function value is one closure of its shape, whatever its type parameters stand for
        // (`(who: W) => boolean` in a method nothing calls): it holds no value of their types. The
        // closures that match it cross (a type parameter matches anything), not every closure.
        p.roots.push((t, w));
    } else if types::mentions_param(cx, t) {
        // Its type, a type parameter, says nothing to the reader: the label names the boundary.
        p.push_wild(w);
    } else if types::is_dynamic(cx, t) && matches!(w.made_dyn, Some((_, None))) {
        // Thrown again, what a `catch` took (std's report of an uncaught error): a value the
        // program threw.
        p.thrown.push(w);
    } else if types::mentions_dynamic(cx, t) {
        // A dynamic type holds what the program made dynamic (`Graph::dynamic`), not every type
        // and closure there is; the rest of the type (`Box<unknown>`) is as any other. A bare
        // `unknown` or `any` has no rest: as a heap root it would reach every type there is.
        p.dynamic.push(w);
        if !types::is_dynamic(cx, t) {
            p.roots.push((t, w));
        }
    } else {
        p.roots.push((t, w));
    }
}
