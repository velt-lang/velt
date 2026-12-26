//! What functions asked and told (record.rs), in text that means the same in every program: for the
//! comparison of two builds and the tests.

use rustc_hash::{FxHashMap, FxHashSet};

use super::record::{Asked, Said, Say};
use super::FuncId;
use crate::vir::{AggId, Ty};

/// [`Asked`] of the function of a symbol, in text that means the same in every program.
#[derive(Clone, Debug)]
pub struct FnAsked {
    pub symbol: String,
    /// Why the function is the program's own, when it is.
    pub own: Option<String>,
    /// `what, about what: the answer`, sorted.
    pub questions: Vec<String>,
    /// What it told the counted types, sorted.
    pub told: Vec<String>,
}

/// [`FnAsked`] of a program.
#[derive(Clone, Debug, Default)]
pub struct AskedProgram {
    pub functions: Vec<FnAsked>,
    /// The functions of the passes before the last, which only find the counted types: what each
    /// asked and told there.
    pub earlier: Vec<Vec<FnAsked>>,
    /// The statics that are one per program and have other contents in another, by index: what
    /// each is, which code that names it means.
    pub statics: Vec<(u32, String)>,
}

impl super::Cx<'_> {
    /// `AskedProgram::statics`.
    fn static_roles(&self) -> Vec<(u32, String)> {
        let mut out = vec![];
        let mut role = |id: crate::vir::StaticId, kind: &str, of: Said| {
            let mut text = format!("{kind} ");
            self.spell_said(&of, &mut text);
            out.push((id.0, text));
        };
        for (key, id) in &self.lay.vtables {
            role(*id, "table", key.say());
        }
        for (t, id) in &self.lay.marks {
            role(*id, "table mark", t.say());
        }
        for ((i, t, slot), id) in &self.lay.slot_tables {
            role(
                *id,
                "slot",
                Said::List(vec![Said::Imp(*i), t.say(), slot.say()]),
            );
        }
        for (key, id) in &self.lay.gen_tables {
            role(*id, "generator", key.say());
        }
        for ((inst, targs), id) in self.all_dicts() {
            role(id, "dictionary", (*inst, targs).say());
        }
        for (d, id) in &self.lay.class_displays {
            role(*id, "display", d.say());
        }
        if let Some(id) = &self.module_desc {
            role(*id, "module", ().say());
        }
        for (t, id) in &self.cycle_descs {
            role(*id, "cycle descriptor", t.say());
        }
        if let Some(id) = &self.cycle_table {
            role(*id, "cycle descriptors", ().say());
        }
        if let Some(id) = &self.symbol_records.table {
            role(*id, "symbols", ().say());
        }
        if let Some(id) = &self.statics_table {
            role(*id, "statics", ().say());
        }
        out
    }

    pub(super) fn said(
        &mut self,
        asked: FxHashMap<FuncId, Asked>,
        earlier: Vec<Vec<FnAsked>>,
    ) -> AskedProgram {
        AskedProgram {
            functions: self.said_by_functions(asked),
            earlier,
            statics: self.static_roles(),
        }
    }

    /// [`FnAsked`] of each function of the pass.
    pub(super) fn said_by_functions(&mut self, asked: FxHashMap<FuncId, Asked>) -> Vec<FnAsked> {
        // For the test of the comparison: a question left out, which must show.
        let dropped = std::env::var("VELT_ASKED_DROP").ok();
        let mut all: Vec<_> = asked.into_iter().collect();
        all.sort_by_key(|(f, _)| f.0);
        let twice = self.spelled_twice(all.iter().map(|(_, a)| a));
        // Of a question by its text, the answers it got: about two types of one spelling it may
        // have two, and which is another build's doesn't show.
        let mut answers: FxHashMap<String, Option<String>> = FxHashMap::default();
        let mut out = vec![];
        for (f, asked) in all {
            let Some(func) = &self.funcs[f.0 as usize] else {
                continue;
            };
            let symbol = func.symbol.clone();
            let mut own = asked
                .own
                .map(|(why, at)| format!("{why} at {}:{}", at.file(), at.line()));
            let mut questions = vec![];
            for (what, of, is) in asked.questions.iter() {
                if Some(*what) == dropped.as_deref() {
                    continue;
                }
                let (mut text, mut answer) = (format!("{what} "), String::new());
                let known = self.spell_said(of, &mut text);
                if !(self.spell_said(is, &mut answer) && known) {
                    own.get_or_insert_with(|| format!("{text}: {answer}"));
                }
                let first = answers
                    .entry(text.clone())
                    .or_insert_with(|| Some(answer.clone()));
                if first.as_ref().is_some_and(|a| *a != answer) {
                    *first = None;
                }
                questions.push((text, answer));
            }
            for of in asked.told.iter().map(|(_, of)| of) {
                of.each(&mut |s| {
                    if let (None, Some(text)) = (&own, twice.get(s)) {
                        own = Some(format!("tells of one of two spelled {text}"));
                    }
                });
            }
            let mut told: Vec<String> = (asked.told.iter())
                .map(|(what, of)| {
                    let mut text = format!("{what} ");
                    if !self.spell_said(of, &mut text) {
                        own.get_or_insert_with(|| text.clone());
                    }
                    text
                })
                .collect();
            told.sort();
            out.push((symbol, own, questions, told));
        }
        let mut out: Vec<FnAsked> = (out.into_iter())
            .map(|(symbol, mut own, questions, told)| {
                let two = |(q, _): &&(String, String)| answers.get(q) == Some(&None);
                if let (None, Some((q, _))) = (&own, questions.iter().find(two)) {
                    own = Some(format!("two answers to {q}"));
                }
                FnAsked {
                    symbol,
                    own,
                    questions: (questions.into_iter())
                        .map(|(q, a)| format!("{q}: {a}"))
                        .collect(),
                    told,
                }
            })
            .collect();
        // Two functions of one symbol are told apart by a number later, in the order they were
        // made.
        let mut seen: FxHashMap<String, usize> = FxHashMap::default();
        for i in 0..out.len() {
            if let Some(first) = seen.insert(out[i].symbol.clone(), i) {
                for i in [first, i] {
                    out[i].own = Some("another function has its symbol".into());
                }
            }
        }
        out
    }

    /// The types and definitions functions said whose spelling another one of them has: told
    /// again by its name, a fact could be about the other.
    fn spelled_twice<'a>(&self, asked: impl Iterator<Item = &'a Asked>) -> FxHashMap<Said, String> {
        let mut seen: FxHashSet<&Said> = FxHashSet::default();
        for a in asked {
            let parts = a.questions.iter().flat_map(|(_, of, is)| [of, is]);
            for p in parts.chain(a.told.iter().map(|(_, of)| of)) {
                p.each(&mut |s| {
                    if matches!(s, Said::Ty(_) | Said::Def(_)) {
                        seen.insert(s);
                    }
                });
            }
        }
        let mut by_text: FxHashMap<String, Vec<&Said>> = FxHashMap::default();
        for s in seen {
            // A type and a definition are told apart by the question.
            let mut text = String::from(if matches!(s, Said::Ty(_)) { "" } else { "def " });
            self.spell_said(s, &mut text);
            by_text.entry(text).or_default().push(s);
        }
        (by_text.into_iter())
            .filter(|(_, all)| all.len() > 1)
            .flat_map(|(text, all)| all.into_iter().map(move |s| (s.clone(), text.clone())))
            .collect()
    }

    /// The size and fields of `agg`, those stored inline too: a long one of them by the
    /// fingerprint of its text, as types that hold two of the next one double at each level.
    /// `memo`: the texts so far, for the same reason.
    pub(super) fn agg_text(&self, agg: AggId, memo: &mut FxHashMap<AggId, String>) -> String {
        if let Some(text) = memo.get(&agg) {
            return text.clone();
        }
        let a = &self.aggs[agg.0 as usize];
        let fields = a.fields.iter().map(|(t, at)| match t {
            Ty::Agg(i) => format!("{}@{at}", self.agg_text(*i, memo)),
            t => format!("{t:?}@{at}"),
        });
        let fields = fields.collect::<Vec<_>>().join(" ");
        let mut text = format!("{{{}/{} {fields}}}", a.size, a.align);
        if text.len() > 256 {
            text = format!("#{:x}", crate::fingerprint::fingerprint(&text));
        }
        memo.insert(agg, text.clone());
        text
    }

    /// Append the text of `said`; does it mean one thing, whatever program says it?
    pub(super) fn spell_said(&self, said: &Said, out: &mut String) -> bool {
        use std::fmt::Write as _;
        match said {
            Said::Num(n) => _ = write!(out, "{n}"),
            Said::Text(t) => _ = write!(out, "{t:?}"),
            Said::Ty(t) => {
                out.push_str(&self.type_key(*t));
                return self.known_everywhere(*t, 0);
            }
            Said::Agg(a) => out.push_str(&self.agg_text(*a, &mut FxHashMap::default())),
            Said::Content(d) => match self.digest(*d) {
                // The code compared has lines: where it starts counts here.
                Some(own) => {
                    _ = write!(out, "{:032x}", own.digest);
                    if let Some(near) = own.place.filter(|_| self.locs.is_some()) {
                        let (at, known) = self.place(near.start);
                        out.push_str(&at);
                        return known;
                    }
                }
                None => {
                    out.push('?');
                    return false;
                }
            },
            Said::Func(f) => {
                let f = self.funcs.get(f.0 as usize).and_then(Option::as_ref);
                out.push_str(f.map_or("?", |f| &f.symbol));
            }
            Said::Imp(i) => {
                let i = self.hir.imp(*i);
                let of = (i.iface, i.iface_args.as_slice(), i.ty).say();
                return self.spell_said(&of, out);
            }
            Said::Unsaid => {
                out.push('?');
                return false;
            }
            Said::At(s) => {
                let (at, known) = self.place(*s);
                out.push_str(&at);
                return known;
            }
            Said::Def(d) => {
                out.push_str(&self.spelled_def(*d));
                return self.named(*d);
            }
            Said::List(l) => {
                out.push('(');
                let mut known = true;
                for (i, s) in l.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    known &= self.spell_said(s, out);
                }
                out.push(')');
                return known;
            }
        }
        true
    }
}
