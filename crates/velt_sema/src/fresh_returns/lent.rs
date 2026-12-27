//! What a function's body may do with a new value before it returns it (`super::fresh_local`)
//! that lets no other code reference it: read it, call a method that keeps it to itself, name it
//! for a while, and lend it to a closure that only fills or reads it and that ends with the call
//! it is passed to (`xs.forEach((x) => { out[x] = 1; })`).

use rustc_hash::FxHashMap;

use super::{keeps_this, Uses};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId};
use crate::{visit, visit_ref};

/// How deep names of names and closures in closures are followed.
const DEPTH: u32 = 8;

/// How many occurrences of `l` may store or pass on its value: those that neither `Uses::allowed`
/// has, nor are the receiver of a method that keeps it to itself, nor name it for a while (`const
/// o = l`, the temporary of `k in l`) without doing so. `None`: a closure may.
pub(super) fn other_uses(cx: &Ctx, l: LocalId, uses: &Uses, depth: u32) -> Option<u32> {
    if captured(cx, l, uses, depth) {
        return None;
    }
    let mut memo = FxHashMap::default();
    let methods = uses.methods.get(&l).into_iter().flatten();
    let keeps = |&&m: &&DefId| only_reads_record(cx, m) || keeps_this(cx, m, &mut memo);
    let kept = methods.filter(keeps).count() as u32;
    let second = uses.second.get(&l).into_iter().flatten();
    let tested = second.filter(|&&m| std_name(cx, m) == Some("recordIn"));
    let names = uses.names.get(&l).into_iter().flatten();
    let named = names.filter(|&&n| depth < DEPTH && other_uses(cx, n, uses, depth + 1) == Some(0));
    let allowed = uses.allowed.get(&l).copied().unwrap_or(0)
        + kept
        + tested.count() as u32
        + named.count() as u32;
    Some(uses.total.get(&l).copied().unwrap_or(0).abs_diff(allowed))
}

/// May a closure created in the body keep `l` or change what it holds? Not one that ends with the
/// call it is passed to and uses `l` as the body itself may.
fn captured(cx: &Ctx, l: LocalId, uses: &Uses, depth: u32) -> bool {
    uses.closures.iter().any(|&c| {
        let Some(Some(Def::Fn(cf))) = cx.defs.get(c.0 as usize) else {
            return true;
        };
        let mut caps = cf.captures.iter().filter(|cap| cap.outer == l).peekable();
        if caps.peek().is_none() {
            return false;
        }
        if depth >= DEPTH || cf.is_async || cf.is_generator || !lent(cx, c, uses) {
            return true;
        }
        let inside = uses_of(cf);
        caps.any(|cap| {
            inside.inits.contains_key(&cap.inner)
                || other_uses(cx, cap.inner, &inside, depth + 1) != Some(0)
        })
    })
}

/// How the body of `f` uses its locals.
fn uses_of(f: &FnDef) -> Uses {
    let mut body = f.body.block.clone();
    let mut uses = Uses::default();
    visit::block(&mut body, &mut uses);
    if let Some(v) = &body.value {
        uses.returns.push((**v).clone());
    }
    uses
}

/// Is closure `c`, wherever the body creates it, an argument of a function that doesn't keep it?
fn lent(cx: &Ctx, c: DefId, uses: &Uses) -> bool {
    let made = uses.closures.iter().filter(|&&x| x == c).count();
    let given = uses.given.iter().filter(|&&(x, _, _)| x == c);
    made == given
        .filter(|&&(_, m, k)| !keeps_param(cx, (m, k), (m, k), &mut FxHashMap::default()))
        .count()
}

/// A parameter: of the function, the one at the index.
type Param = (DefId, usize);

/// May the function keep the function value its parameter `p` gets past the call? Not one it only
/// calls, or passes on to a function that doesn't keep it either. `root` is the parameter asked
/// for: a recursive call that passes it on to itself keeps nothing more. (Any other one still
/// being decided counts as kept.)
fn keeps_param(cx: &Ctx, p: Param, root: Param, memo: &mut FxHashMap<Param, bool>) -> bool {
    if let Some(&b) = memo.get(&p) {
        return b && p != root;
    }
    memo.insert(p, true);
    // A program's override may.
    if crate::ownership::by_program::may_override(cx, p.0) {
        return true;
    }
    let b = match cx.defs.get(p.0 .0 as usize) {
        Some(Some(Def::Fn(f))) if !f.is_async && !f.is_generator => {
            (f.params.get(p.1)).is_none_or(|x| keeps_value(cx, f, x.local, root, memo))
        }
        _ => true,
    };
    memo.insert(p, b);
    b
}

/// May the body of `f` keep the function value in its local `l` ([`keeps_param`])?
fn keeps_value(
    cx: &Ctx,
    f: &FnDef,
    l: LocalId,
    root: Param,
    memo: &mut FxHashMap<Param, bool>,
) -> bool {
    let is_l = |e: &Expr| matches!(e.kind, E::Local(x, _) if x == l);
    let (mut total, mut called) = (0, 0);
    let (mut passed, mut closures, mut given) = (vec![], vec![], vec![]);
    visit_ref::exprs(&f.body.block, &mut |e: &Expr| match &e.kind {
        E::Local(x, _) if *x == l => total += 1,
        E::Closure(c) => closures.push(*c),
        E::Call {
            callee: Callee::Indirect(x),
            ..
        } if is_l(x) => called += 1,
        E::Call {
            callee: Callee::Def(m, _),
            args,
        } => {
            for (k, a) in args.iter().enumerate() {
                match a.kind {
                    E::Closure(c) => given.push((c, (*m, k))),
                    _ if is_l(a) => passed.push((*m, k)),
                    _ => {}
                }
            }
        }
        _ => {}
    });
    passed.retain(|&p| !keeps_param(cx, p, root, memo));
    if total != called + passed.len() {
        return true;
    }
    closures.into_iter().any(|c| {
        let Some(Some(Def::Fn(cf))) = cx.defs.get(c.0 as usize) else {
            return true;
        };
        let Some(cap) = cf.captures.iter().find(|cap| cap.outer == l) else {
            return false;
        };
        let held = match given.iter().find(|(x, _)| *x == c) {
            Some(&(_, p)) => keeps_param(cx, p, root, memo),
            None => true,
        };
        held || cf.is_async || cf.is_generator || keeps_value(cx, cf, cap.inner, root, memo)
    })
}

/// `(f, init)` where `e` is `xs.reduce(f, init)` with the function written out: its value is
/// `init` or what `f` returned last, given the one before.
pub(super) fn folded<'e>(cx: &Ctx, e: &'e Expr) -> Option<(DefId, &'e Expr)> {
    let E::Call {
        callee: Callee::Def(d, _),
        args,
    } = &e.kind
    else {
        return None;
    };
    let [_, f, init] = &args[..] else {
        return None;
    };
    let E::Closure(c) = f.kind else {
        return None;
    };
    let (_, method) = std_name(cx, *d)?.rsplit_once('.')?;
    matches!(method, "reduce" | "reduceRight").then_some((c, init))
}

/// Does std's `d`, given a record first, keep nothing of it but its values? The methods of
/// `Record` (`r[k]`, `r[k] = v`, `k in r`), which pass the record on only to hooks that do no
/// more, and the lists `Object.keys` and its like make.
fn only_reads_record(cx: &Ctx, d: DefId) -> bool {
    if record_method(cx, d).is_some() {
        return cx.fn_info(d).this.is_some();
    }
    matches!(
        std_name(cx, d),
        Some("Object.keys" | "Object.values" | "Object.entries")
    )
}

/// The name of function `d`, when it is one of std's.
pub(super) fn std_name<'c>(cx: &'c Ctx, d: DefId) -> Option<&'c str> {
    let info = cx.try_fn(d)?;
    let name = info.name.rsplit("::").next()?;
    cx.scopes[info.module].is_std.then_some(name)
}

/// The symbol naming `d`, when it is one of std's `Record` methods.
pub(super) fn record_method<'c>(cx: &'c Ctx, d: DefId) -> Option<&'c str> {
    // The class's own methods (`Record.`) and those std/lang/record adds (`Record<K, V>.`).
    let (of, method) = std_name(cx, d)?.split_once('.')?;
    if of != "Record" && !of.starts_with("Record<") {
        return None;
    }
    let at = method.find("Symbol(")?;
    Some(method[at + 7..].trim_end_matches(')'))
}
