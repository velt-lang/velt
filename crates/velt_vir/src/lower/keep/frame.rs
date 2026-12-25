//! The state of a kept `async` function (`AsyncInfo`): what lowering its poll function finds out for
//! those who make and await one, said so that another program can make the same.
//!
//! Its fields hold values of the program's types, whose layouts are known by number. Each is said
//! by a question that has the layout for its answer, which the other program asks.

use rustc_hash::FxHashMap;

use super::Unsay;
use crate::lower::async_fn::AsyncInfo;
use crate::lower::record::{Records, Said, Say as _};
use crate::lower::{Cx, FuncId};
use crate::vir::{AggId, AggLayout, Ty, STR_AGG};

/// A string's layout among those there is one of.
const STRING: u64 = u64::MAX;

/// How the pass's layouts are asked for, and its states.
pub(super) struct Frames {
    /// The question that has the layout for its answer, or the number of one there is one of.
    layouts: FxHashMap<AggId, Said>,
    polls: FxHashMap<FuncId, AsyncInfo>,
}

impl Frames {
    pub(super) fn of(cx: &Cx, records: &Records) -> Frames {
        let mut layouts = FxHashMap::default();
        for q in &records.questions {
            if let (Said::Agg(a), false) = (&q.is, q.varies) {
                (layouts.entry(*a)).or_insert_with(|| Said::List(vec![q.what.say(), q.of.clone()]));
            }
        }
        for ((def, targs), info) in &cx.asyncs {
            let of = (*def, targs).say();
            layouts.insert(info.state, Said::List(vec!["frame".say(), of]));
        }
        // A string's is the first of every program.
        layouts.insert(STR_AGG, Said::Num(STRING));
        for (a, one) in cx.one_aggs() {
            layouts.insert(a, Said::Num(one as u64));
        }
        let polls = cx.asyncs.values().map(|i| (i.poll, i.clone())).collect();
        Frames { layouts, polls }
    }

    /// What the state of `f` holds that can't be said (`VELT_LOWER_PROFILE`).
    pub(super) fn unsaid(&self, cx: &Cx, f: FuncId) -> String {
        let state = self.polls.get(&f).map(|i| &cx.aggs[i.state.0 as usize]);
        let fields = state.iter().flat_map(|s| &s.fields);
        let unsaid = fields.filter_map(|(t, _)| match t {
            Ty::Agg(a) if !self.layouts.contains_key(a) => Some(&*cx.aggs[a.0 as usize].name),
            _ => None,
        });
        unsaid.collect::<Vec<_>>().join(", ")
    }

    /// The state of `f`, when it is a poll function; `Some(None)`: one that can't be said.
    pub(super) fn said(&self, cx: &Cx, f: FuncId) -> Option<Option<Said>> {
        let info = self.polls.get(&f)?;
        let ty = |t: &Ty| match t {
            Ty::Agg(a) => self.layouts.get(a).cloned(),
            t => Some(t.say()),
        };
        let layout = &cx.aggs[info.state.0 as usize];
        let fields = layout
            .fields
            .iter()
            .map(|(t, at)| Some(Said::List(vec![ty(t)?, at.say()])));
        let said = || {
            Some(Said::List(vec![
                layout.name.as_str().say(),
                layout.size.say(),
                layout.align.say(),
                Said::List(fields.collect::<Option<_>>()?),
                info.inputs.as_slice().say(),
                ty(&info.result)?,
                info.ctx.say(),
            ]))
        };
        Some(said())
    }
}

/// The state that [`Frames::said`] said, of the poll function `poll` here.
pub(super) fn made(cx: &mut Cx, poll: FuncId, said: &Said) -> Option<AsyncInfo> {
    let Said::List(of) = said else { return None };
    let [name, size, align, Said::List(fields), inputs, result, ctx] = of.as_slice() else {
        return None;
    };
    let mut all = Vec::with_capacity(fields.len());
    for field in fields {
        let Said::List(field) = field else {
            return None;
        };
        let [t, at] = field.as_slice() else {
            return None;
        };
        all.push((ty(cx, t)?, u32::unsay(at)?));
    }
    let layout = AggLayout {
        name: String::unsay(name)?,
        size: u32::unsay(size)?,
        align: u32::unsay(align)?,
        fields: all,
    };
    let inputs = Vec::unsay(inputs)?;
    let ctx = Option::unsay(ctx)?;
    let result = ty(cx, result)?;
    cx.aggs.push(layout);
    Some(AsyncInfo {
        poll,
        state: AggId(cx.aggs.len() as u32 - 1),
        inputs,
        result,
        ctx,
    })
}

fn ty(cx: &mut Cx, said: &Said) -> Option<Ty> {
    match said {
        Said::Num(STRING) => Some(Ty::Agg(STR_AGG)),
        Said::Num(n) => {
            let one = crate::lower::layout::OneAgg::numbered(*n)?;
            Some(Ty::Agg(cx.one_agg(one)))
        }
        Said::List(l) => {
            let [Said::Text(what), of] = l.as_slice() else {
                return None;
            };
            match cx.ask_again(what, of)? {
                Said::Agg(a) => Some(Ty::Agg(a)),
                // The state is the first of what a frame's answer has.
                Said::List(l) if &**what == "frame" => match l.first()? {
                    Said::Agg(a) => Some(Ty::Agg(*a)),
                    Said::List(l) => match l.first()? {
                        Said::Agg(a) => Some(Ty::Agg(*a)),
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            }
        }
        t => Ty::unsay(t),
    }
}
