//! Whether dropping a value may run a `[Symbol.dispose]()`, which is code of the program: the
//! analyses that rely on nothing running in a stretch of code (`elems_stay`, `cursor_lets`) count
//! a drop that may be a value's last reference as running it.

use std::cell::{OnceCell, RefCell};

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::ownership::local_async::subclass_map;

/// What [`Disposes::may`] found, for the whole check: a program has few types and many places that
/// ask of them, and each answer needs the class's subclasses.
#[derive(Default)]
pub(in crate::ownership) struct Disposes {
    known: RefCell<FxHashMap<TyId, bool>>,
    /// Every class that others extend, with those (`subclass_map`): one walk of the classes for
    /// all the types, not one for each.
    below: OnceCell<Below>,
}

impl Disposes {
    /// Can dropping a value of type `t` run a `[Symbol.dispose]()`?
    pub(super) fn may(&self, cx: &Ctx, t: TyId) -> bool {
        if let Some(&known) = self.known.borrow().get(&t) {
            return known;
        }
        let below = self.below.get_or_init(|| {
            #[cfg(test)]
            tests::count(cx.info.len());
            subclass_map(cx)
        });
        let may = may_dispose_in(cx, below, t, false, &mut vec![]);
        self.known.borrow_mut().insert(t, may);
        may
    }
}

type Below = FxHashMap<DefId, Vec<DefId>>;

/// The types asked, each with `in_adt`: a type parameter answers differently inside a class's fields.
type Seen = Vec<(TyId, bool)>;

/// [`Disposes::may`] with the types `seen`: its class, a base or a subclass
/// of it declares one, or a part of it can (a field, element or payload)? An interface, function
/// or promise value may hold anything; a type parameter too, but inside a class's fields, where
/// the type arguments answer for it.
fn may_dispose_in(cx: &Ctx, below: &Below, t: TyId, in_adt: bool, seen: &mut Seen) -> bool {
    if seen.contains(&(t, in_adt)) {
        return false;
    }
    seen.push((t, in_adt));
    match cx.ty.kind(t).clone() {
        TyKind::Param(_) => !in_adt,
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
            may_dispose_in(cx, below, x, in_adt, seen)
        }
        TyKind::Map(a, b) | TyKind::Result(a, b) => {
            may_dispose_in(cx, below, a, in_adt, seen) || may_dispose_in(cx, below, b, in_adt, seen)
        }
        TyKind::Tuple(xs) => xs
            .iter()
            .any(|&x| may_dispose_in(cx, below, x, in_adt, seen)),
        TyKind::Adt(d, args) => {
            args.iter()
                .any(|&x| may_dispose_in(cx, below, x, in_adt, seen))
                || adt_may_dispose(cx, below, d, seen)
        }
        TyKind::Dyn(..)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Promise(..)
        | TyKind::Op(..) => true,
        // Plain values and raw pointers hold nothing a drop releases.
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Literal(_)
        | TyKind::Symbol
        | TyKind::Simd(_)
        | TyKind::Ptr(_) => false,
        // A kind added later answers "may" until it is listed.
        #[allow(unreachable_patterns)]
        _ => true,
    }
}

/// [`may_dispose_in`] for the class (or other definition) `d` and its subclasses.
fn adt_may_dispose(cx: &Ctx, below: &Below, d: DefId, seen: &mut Seen) -> bool {
    let Some(a) = cx.adt(d) else {
        // A union or enum: a member's value goes with it.
        return cx.enum_info(d).is_none_or(|e| {
            let mut members = e.variants.iter().flat_map(|v| &v.payload);
            members.any(|&t| may_dispose_in(cx, below, t, true, seen))
        });
    };
    // The program's subclasses, which the check of a unit doesn't know, may declare one.
    if crate::ownership::by_program::may_extend(cx, d) {
        return true;
    }
    let mut related: Vec<DefId> = vec![d];
    related.extend(below.get(&d).into_iter().flatten());
    let mut base = a.base;
    // As far as `Ctx::class_extends` looks: a class that extends itself is reported elsewhere.
    for _ in 0..64 {
        let Some((b, _)) = base.and_then(|b| cx.class_of(b)) else {
            break;
        };
        related.push(b);
        base = cx.adt(b).and_then(|b| b.base);
    }
    #[cfg(test)]
    tests::count(related.len());
    let related = || related.iter().filter_map(|&s| cx.adt(s));
    related().any(|b| b.has_dispose)
        || (related().flat_map(|b| b.fields.iter()))
            .any(|f| may_dispose_in(cx, below, f.ty, true, seen))
        // The type asked about doesn't say what a subclass's own type parameters are given (`Sub<T>`
        // behind an `Animal`), so they answer for themselves.
        || (below.get(&d).into_iter().flatten().filter_map(|&s| cx.adt(s)))
            .flat_map(|s| s.fields.get(s.own_fields_start..).unwrap_or_default())
            .any(|f| may_dispose_in(cx, below, f.ty, false, seen))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use crate::script_locals::sema_tests::programs;
    use crate::{CheckOptions, SEMA_STACK_BUDGET, SEMA_STACK_BYTES};

    thread_local! {
        /// How many definitions the answers went through.
        static STEPS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn count(n: usize) {
        STEPS.set(STEPS.get() + n);
    }

    /// The steps of checking a program of `n` classes, each walked by a loop that asks of it.
    fn steps(n: usize) -> usize {
        let mut src = String::new();
        for i in 0..n {
            src.push_str(&format!(
                "class C{i} {{ d: number = 0; up: C{i} | null = null; }}\n\
                 function walk{i}(leaf: C{i}): number {{ let s = 0; let cur: C{i} | null = leaf; \
                 while (cur !== null) {{ s += cur.d; cur = cur.up; }} return s; }}\n\
                 console.log(walk{i}(new C{i}()));\n"
            ));
        }
        let file = programs::repo_root().join("tests/inline/main.velt");
        let l = programs::load_src_lenient_at(&file, &src);
        let (modules, root) = (&l.modules, l.root);
        let run = || {
            STEPS.set(0);
            let opts = CheckOptions::default();
            let (_, diags) = crate::check_on_current_thread(
                modules,
                root,
                opts,
                &[],
                None,
                None,
                SEMA_STACK_BUDGET,
            );
            let shown: Vec<&String> = diags.iter().map(|d| &d.message).collect();
            assert!(diags.is_empty(), "{shown:?}");
            STEPS.get()
        };
        std::thread::scope(|s| {
            let spawned = std::thread::Builder::new()
                .stack_size(SEMA_STACK_BYTES)
                .spawn_scoped(s, run);
            spawned.expect("sema thread").join().expect("sema thread")
        })
    }

    /// Each class is looked at a few times, however many others the program has: asking every
    /// class about every other made a check of 100k lines a fifth slower (#5249).
    #[test]
    fn the_classes_of_a_program_are_walked_once_for_all_its_types() {
        let (small, large) = (steps(20), steps(220));
        assert!(small > 0, "nothing asked");
        // A new class is one definition of the walk, with its constructor and function.
        assert!(
            large - small < 200 * 16,
            "{small} steps for 20 classes, {large} for 220"
        );
    }
}
