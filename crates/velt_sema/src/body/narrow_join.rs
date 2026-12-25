//! Joining narrowing facts (`narrow.rs`): what holds where either of two conditions does, for
//! `||`'s true branch and `&&`'s false branch.

use super::narrow::literal_facts::join_literals;
use super::narrow::Fact;
use super::FnCx;
use crate::hir::{LocalId, TyId};

impl FnCx<'_, '_> {
    /// The facts that hold when either `a` or `b` does: per local, null tests both make, the
    /// union members either allows, and the nearest class both `instanceof` tests imply.
    pub(super) fn join_facts(&mut self, a: &[Fact], b: &[Fact]) -> Vec<Fact> {
        let mut out = vec![];
        for fa in a {
            match fa {
                Fact::NonNull(_) | Fact::Excludes(..) | Fact::NotBool(..) | Fact::HasKey(..) => {
                    if b.contains(fa) && !out.contains(fa) {
                        out.push(fa.clone());
                    }
                }
                Fact::Members(l, _) => {
                    // Each side's facts about `l` all hold together (`typeof c !== "string"`
                    // and then `typeof c === "number"`): intersect them per side, then join.
                    let done = out
                        .iter()
                        .any(|f| matches!(f, Fact::Members(m, _) if m == l));
                    if let (false, Some(va), Some(vb)) =
                        (done, members_in(a, *l), members_in(b, *l))
                    {
                        let mut vs = va;
                        vs.extend(vb);
                        vs.sort_unstable();
                        vs.dedup();
                        out.push(Fact::Members(*l, vs));
                    }
                }
                Fact::Literals(l, va) => {
                    let vb = b.iter().find_map(|f| match f {
                        Fact::Literals(m, vs) if m == l => Some(vs),
                        _ => None,
                    });
                    let done = (out.iter()).any(|f| matches!(f, Fact::Literals(m, _) if m == l));
                    if let (Some(vb), false) = (vb, done) {
                        out.push(Fact::Literals(*l, join_literals(va, vb)));
                    }
                }
                Fact::Class(l, ta) => {
                    let tb = b.iter().find_map(|f| match f {
                        Fact::Class(m, t) if m == l => Some(*t),
                        _ => None,
                    });
                    let done = out.iter().any(|f| matches!(f, Fact::Class(m, _) if m == l));
                    if let (Some(tb), false) = (tb, done) {
                        let c = if *ta == tb {
                            Some(tb)
                        } else {
                            self.common_class(*l, *ta, tb)
                        };
                        // `el instanceof HTMLElement || el instanceof SVGElement`: one of
                        // the two `lib.dom` interfaces, as under `tsc`.
                        let c = c.or_else(|| self.dom_join(*ta, tb));
                        // `u === "a" || u === "b"` on an `unknown`: `"a" | "b"`.
                        let c = c.or_else(|| self.unknown_values_join(*l, *ta, tb));
                        // `u instanceof Map || u instanceof Box` on an `unknown`: read through
                        // `any` either way (`dynamic_narrow`).
                        let c = c.or_else(|| self.dynamic_join(*l));
                        if let Some(c) = c {
                            out.push(Fact::Class(*l, c));
                        }
                    }
                }
            }
        }
        // A class fact on a union local holds for the one member it is narrowed to.
        let wide: Vec<LocalId> = out
            .iter()
            .filter_map(|f| match f {
                Fact::Members(l, vs) if vs.len() > 1 => Some(*l),
                _ => None,
            })
            .collect();
        out.retain(|f| !matches!(f, Fact::Class(l, _) if wide.contains(l)));
        out
    }

    /// The nearest class that class types `a` and `b` both extend, when it narrows local `l`
    /// (it is not the class `l` is declared with).
    fn common_class(&mut self, l: LocalId, a: TyId, b: TyId) -> Option<TyId> {
        let mut cur = a;
        let mut found = None;
        for _ in 0..64 {
            let (d, _) = self.cx.class_of(cur)?;
            if self.cx.is_instance_of(b, d) {
                found = Some((cur, d));
                break;
            }
            cur = self.cx.base_of(cur)?;
        }
        let (c, d) = found?;
        if c == a || c == b {
            // One test's class extends the other's: the latter was a valid target already.
            return Some(c);
        }
        if self.token_path(l).is_some() {
            return None;
        }
        let ty = self.local_ty(l);
        let ty = self.cx.ty.core(ty).unwrap_or(ty);
        let declared = self.cx.union_members(ty).unwrap_or_else(|| vec![ty]);
        let is_declared = declared
            .iter()
            .any(|t| self.cx.class_of(*t).is_some_and(|(e, _)| e == d));
        (!is_declared).then_some(c)
    }
}

/// The union members `facts` together allow local `l` (the intersection of their `Members`
/// facts about it; `None`: they say nothing about its members).
fn members_in(facts: &[Fact], l: LocalId) -> Option<Vec<u32>> {
    let mut out: Option<Vec<u32>> = None;
    for f in facts {
        if let Fact::Members(m, vs) = f {
            if *m == l {
                out = Some(match out {
                    Some(cur) => cur.into_iter().filter(|v| vs.contains(v)).collect(),
                    None => vs.clone(),
                });
            }
        }
    }
    out
}
