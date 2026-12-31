//! What a function that may run again depends on (a study; poc/ui-ssr/compiled/CONTRACT.md).
//! Nothing in a build calls it: only its test does.
//!
//! A library promises that a function it is given may run again and that only its latest result
//! counts ([`Again`]), and that a member of a class is a *place*: reading it gives what was last
//! written through it, and a write tells who reads it ([`Places`]). For each such function of a
//! program, [`analyse`] says for each value written in its TSX which places it depends on.
//!
//! - **By path.** A place is known as the way to it from what stays the same while the function
//!   lives: a constant it captured, then fields that nobody writes (`store.count.value`), a field
//!   of the object its maker was given (`props.title`, a place of its own), an element
//!   (`todos[].done.value`).
//! - **Loose.** A value may also read what can change and is no place: a variable assigned
//!   somewhere, a field of an object type some code writes, an array some code changes in place, the
//!   clock. Running the function again would show it, so such a value belongs to every change.
//! - **Unknown.** A place the way to which isn't known, or a function that isn't: only following
//!   the reads as they happen can tell.
//! - **Whole.** A function with an effect can only be run again as a whole.
//!
//! In doubt it is the worse one: what is claimed must hold whatever the program does. An early
//! `return`, a condition and a loop count for all that depends on them.

mod eval;
mod facts;
mod value;

use std::collections::BTreeSet;

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Program};
use crate::visit_ref::{self, Visit};

use self::eval::Eval;
use self::facts::Facts;
pub use self::value::Deps;

/// `function` promises: the function given as its argument `param` may run again, or, with
/// `result`, the one that function returns.
#[derive(Clone, Debug)]
pub struct Again {
    pub function: String,
    pub param: usize,
    pub result: bool,
    /// Where the maker finds the object whose fields are places (what a component is given): its
    /// first argument, or this field of it (`({ props }) => …`).
    pub given: Option<String>,
}

/// Members of class `class` that are places.
#[derive(Clone, Debug)]
pub struct Places {
    pub class: String,
    pub members: Vec<String>,
}

/// What the libraries of a program promise. Without any, nothing of the program is looked at.
#[derive(Clone, Debug, Default)]
pub struct Promises {
    pub again: Vec<Again>,
    pub places: Vec<Places>,
}

/// A function that may run again.
#[derive(Debug)]
pub struct Repeated {
    pub span: Span,
    /// Why it can only run again as a whole.
    pub whole: BTreeSet<String>,
    /// The values asked for that stand in it, in source order.
    pub values: Vec<(Span, Deps)>,
}

/// The functions of `p` that may run again, and what the values at `asked` depend on in each.
pub fn analyse(p: &Program, promises: &Promises, asked: &[Span]) -> Vec<Repeated> {
    if promises.again.is_empty() {
        return vec![];
    }
    let facts = Facts::of(p);
    let mut found = vec![];
    for (i, def) in p.defs.iter().enumerate() {
        let mut calls = Calls {
            p,
            promises,
            within: DefId(i as u32),
            found: &mut found,
        };
        match def {
            Def::Fn(f) if !facts::of_std(&f.name) => visit_ref::block(&f.body.block, &mut calls),
            // `const Row = component((props) => …)` of a module.
            Def::Global(g) if !facts::of_std(&g.name) => visit_ref::expr(&g.init, &mut calls),
            _ => {}
        }
    }
    let asked: BTreeSet<(u32, u32, u32)> = asked.iter().map(key).collect();
    let mut out: FxHashMap<(u32, u32, u32), Repeated> = FxHashMap::default();
    for (maker, again) in found {
        let mut e = Eval::new(p, promises, &facts, &asked);
        let Some(span) = e.repeated(maker, again) else {
            continue;
        };
        let made = out.entry(key(&span)).or_insert_with(|| Repeated {
            span,
            whole: BTreeSet::new(),
            values: vec![],
        });
        // The same source checked more than once (a body that writes, a value): all that any says.
        made.whole.append(&mut e.whole);
        for (at, deps) in e.values {
            match made.values.iter_mut().find(|(s, _)| *s == at) {
                Some((_, d)) => d.add(&deps),
                None => made.values.push((at, deps)),
            }
        }
    }
    // What was asked for and never met isn't known: the check may have made something else of it.
    for r in out.values_mut() {
        let (file, lo, hi) = key(&r.span);
        for &(f, l, h) in asked.range((file, lo, 0)..=(file, hi, u32::MAX)) {
            let met = |(s, _): &(Span, Deps)| key(s) == (f, l, h);
            if h <= hi && !r.values.iter().any(met) {
                let mut deps = Deps::default();
                deps.unknown.insert("it was not met".to_string());
                r.values.push((Span::new(r.span.file, l, h), deps));
            }
        }
    }
    let mut out: Vec<Repeated> = out.into_values().collect();
    out.sort_by_key(|r| key(&r.span));
    for r in &mut out {
        r.values.sort_by_key(|(s, _)| key(s));
    }
    out
}

fn key(s: &Span) -> (u32, u32, u32) {
    (s.file.0, s.lo, s.hi)
}

struct Calls<'a, 'b> {
    p: &'a Program,
    promises: &'a Promises,
    /// The function whose body is walked.
    within: DefId,
    /// The functions given: the one written, the function it is written in, and the promise.
    found: &'b mut Vec<((DefId, DefId), &'a Again)>,
}

impl Visit for Calls<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return;
        };
        let name = facts::fn_name(self.p, *d);
        for a in &self.promises.again {
            if facts::is_named(name, &a.function) {
                if let Some(E::Closure(k)) = args.get(a.param).map(|x| &facts::bare(x).kind) {
                    self.found.push(((*k, self.within), a));
                }
            }
        }
    }
}
