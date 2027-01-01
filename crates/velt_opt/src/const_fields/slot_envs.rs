//! What the environments of the closures an initializer puts into slots hold (`slots`): every
//! environment of a function in one walk over it, however many slots it fills.

use rustc_hash::FxHashMap;
use velt_vir::vir::{AggId, Const, Function, Local, Operand, Proj, Rvalue, Stmt, Ty};

use super::fields::Known;
use crate::visit::{stmt_places, term_places, PlaceUse};

/// Where an environment's pointer goes into its closure: the statement (block, index), and the
/// type of a function value.
pub(super) struct Asked {
    pub(super) at: (usize, usize),
    pub(super) closure: AggId,
}

/// What a walk has seen of one environment's pointer.
struct Seen {
    asked: Asked,
    agg: Option<AggId>,
    /// Per field: how often it is stored into, and the closure of the one store in the asked
    /// statement's block before it.
    fields: FxHashMap<u32, (u32, Option<Known>)>,
    defs: u32,
    ok: bool,
    /// In the statement at hand: its uses as a value, and the field it is stored into through.
    reads: u32,
    write: Option<u32>,
}

/// The functions in the environments at the locals `asked` names, each put into a closure by the
/// statement asked with it: the fields stored once, before it in its block, with a closure of
/// constant code. An environment whose pointer is used for anything but such stores and that
/// closure is left out.
pub(super) fn known(func: &Function, asked: Vec<(Local, Asked)>) -> FxHashMap<Local, Known> {
    let mut seen: FxHashMap<Local, Seen> = FxHashMap::default();
    for (env, asked) in asked {
        let new = Seen {
            asked,
            agg: None,
            fields: FxHashMap::default(),
            defs: 0,
            ok: true,
            reads: 0,
            write: None,
        };
        // One pointer in two closures is followed for neither.
        let twice = seen.insert(env, new).is_some();
        if let (true, Some(s)) = (twice, seen.get_mut(&env)) {
            s.ok = false;
        }
    }
    if seen.is_empty() {
        return FxHashMap::default();
    }
    let mut touched: Vec<Local> = vec![];
    for (bi, block) in func.blocks.iter().enumerate() {
        for (si, stmt) in block.stmts.iter().enumerate() {
            stmt_places(stmt, &mut |p, how| {
                let Some(s) = seen.get_mut(&p.local) else {
                    return;
                };
                touched.push(p.local);
                match (p.proj.as_slice(), how) {
                    ([], PlaceUse::Read) => s.reads += 1,
                    ([], PlaceUse::Write) => s.defs += 1,
                    ([Proj::Deref(Ty::Agg(a)), Proj::Field(f)], PlaceUse::Write)
                        if *s.agg.get_or_insert(*a) == *a =>
                    {
                        s.write = Some(*f)
                    }
                    _ => s.ok = false,
                }
            });
            touched.sort_unstable_by_key(|l| l.0);
            touched.dedup();
            for env in touched.drain(..) {
                let Some(s) = seen.get_mut(&env) else {
                    continue;
                };
                // Its only use as a value is the closure it goes into.
                let here = (bi, si) == s.asked.at;
                s.ok &= s.reads == u32::from(here);
                let before = bi == s.asked.at.0 && si < s.asked.at.1;
                if let (Some(f), Stmt::Assign(_, rv)) = (s.write.take(), stmt) {
                    let entry = s.fields.entry(f).or_default();
                    entry.0 += 1;
                    entry.1 = captured(rv, s.asked.closure).filter(|_| before);
                }
                s.reads = 0;
            }
        }
        term_places(&block.term, &mut |p, _| {
            if let Some(s) = seen.get_mut(&p.local) {
                s.ok = false;
            }
        });
    }
    (seen.into_iter())
        .filter_map(|(env, s)| {
            let mut nested: Vec<(u32, Known)> = (s.fields.into_iter())
                .filter(|(_, (count, _))| *count == 1)
                .filter_map(|(f, (_, known))| Some((f, known?)))
                .collect();
            nested.sort_by_key(|(f, _)| *f);
            let known = Known {
                agg: s.agg?,
                fields: vec![],
                nested,
            };
            (s.ok && s.defs == 1 && !known.nested.is_empty()).then_some((env, known))
        })
        .collect()
}

/// What `rv` stores, if that is a closure of constant code: its code, and its environment where it
/// has none.
fn captured(rv: &Rvalue, closure: AggId) -> Option<Known> {
    let Rvalue::Aggregate(c, ops) = rv else {
        return None;
    };
    let [Operand::Const(code @ Const::Func(_), t), its] = ops.as_slice() else {
        return None;
    };
    let mut fields = vec![(0, code.clone(), *t)];
    // One that captures nothing has no environment, which is known too.
    if let Operand::Const(none @ Const::Int(_), u) = its {
        fields.push((1, none.clone(), *u));
    }
    (*c == closure).then_some(Known {
        agg: closure,
        fields,
        nested: vec![],
    })
}
