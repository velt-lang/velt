//! The constants callers pass, for builds that keep functions' code (#5249).
//!
//! The debug pipeline narrows a function's numbers by what every one of its callers passes it
//! (`numrep::params`): a loop to a parameter counts in an integer. So kept code is right only where
//! the callers still pass the same. Each function kept says what it passes ([`passes`]), by symbol, as its
//! body isn't there in the build that takes it; from those and the functions there are, the build
//! knows what is passed to each ([`Passed`]) before it is optimized, and compares it with what the
//! kept code was made for ([`Passed::said`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{Const, Function, Operand, Program, StaticData, StaticId};

use crate::numrep::fact::Fact;
use crate::numrep::params::{self, Calls, ParamFacts};

/// What callers pass the functions of a program.
pub struct Passed {
    pub(crate) facts: ParamFacts,
}

impl Passed {
    /// Of `program`, as it is before inlining, which leaves a caller's constants as they are.
    pub fn by(program: &Program) -> Passed {
        let funcs: Vec<&Function> = program.funcs.iter().collect();
        Passed::of(&funcs, &program.statics, &KeptPasses::default())
    }

    /// Of the program of `funcs`, those of `kept` as said there: such a one's body is a stand-in.
    pub fn of(funcs: &[&Function], statics: &[StaticData], kept: &KeptPasses) -> Passed {
        let there = |i: usize| kept.calls.get(i).and_then(Option::as_ref);
        let made: Vec<Calls> = (funcs.iter().enumerate())
            .filter(|(i, _)| there(*i).is_none())
            .map(|(_, f)| params::calls_of(f))
            .collect();
        let parts = kept.calls.iter().flatten().chain(&made);
        Passed {
            facts: params::merge(funcs, statics, parts),
        }
    }

    /// What is known of the parameters of the function `symbol`, the same bytes for the same. Empty:
    /// nothing.
    pub fn said(&self, symbol: &str) -> Vec<u8> {
        let mut out = vec![];
        if let Some(facts) = self.facts.get(symbol) {
            put_facts(facts, &mut out);
        }
        out
    }
}

/// What the kept functions of a program pass ([`passes`]), read.
#[derive(Default)]
pub struct KeptPasses {
    /// By function; `None`: one with a body.
    calls: Vec<Option<Calls>>,
}

impl KeptPasses {
    /// `said`: what each of `funcs` that is kept passes.
    pub fn read(funcs: &[&Function], said: &FxHashMap<&str, &[u8]>) -> KeptPasses {
        if said.is_empty() {
            return KeptPasses::default();
        }
        let mut at = Symbols::default();
        at.one.reserve(funcs.len());
        for (i, f) in funcs.iter().enumerate() {
            if let Some(before) = at.one.insert(&f.symbol, i as u32) {
                let all = at.several.entry(&f.symbol).or_insert_with(|| vec![before]);
                all.push(i as u32);
            }
        }
        let mut calls: Vec<(&Function, Option<Calls>)> = funcs.iter().map(|f| (*f, None)).collect();
        crate::parallel::for_each(
            &mut calls,
            || (),
            |(), (f, calls)| {
                *calls = (said.get(f.symbol.as_str())).map(|said| read_calls(said, &at));
            },
        );
        KeptPasses {
            calls: calls.into_iter().map(|(_, calls)| calls).collect(),
        }
    }
}

/// What `f` passes the functions it calls, and whose address it takes, also through the `statics`
/// that are its own: a build that takes `f` makes none of those. The others, for which `made` holds,
/// it makes, with what they hold in its program.
pub fn passes(
    f: &Function,
    funcs: &[Function],
    statics: &[StaticData],
    made: impl Fn(StaticId) -> bool,
) -> Vec<u8> {
    let mut calls = params::calls_of(f);
    let mut work: Vec<StaticId> = vec![];
    let mut visit = |op: &Operand| {
        if let Operand::Const(Const::Static(s), _) = op {
            work.push(*s);
        }
    };
    for b in &f.blocks {
        for s in &b.stmts {
            crate::visit::stmt_operands(s, &mut visit);
        }
        crate::visit::term_operands(&b.term, &mut visit);
    }
    let mut seen = FxHashSet::default();
    while let Some(s) = work.pop() {
        if made(s) || !seen.insert(s.0) {
            continue;
        }
        for (_, c) in statics.get(s.0 as usize).iter().flat_map(|s| &s.relocs) {
            match c {
                Const::Func(f) => calls.taken.push(f.0),
                Const::Static(s) => work.push(*s),
                _ => {}
            }
        }
    }
    let symbol = |id: u32| funcs.get(id as usize).map_or("", |f| f.symbol.as_str());
    let mut taken: Vec<&str> = calls.taken.iter().map(|id| symbol(*id)).collect();
    taken.sort_unstable();
    taken.dedup();
    let mut out = vec![];
    put_num(taken.len(), &mut out);
    taken.iter().for_each(|s| put_text(s, &mut out));
    for (id, facts) in &calls.calls {
        put_text(symbol(*id), &mut out);
        put_facts(facts, &mut out);
    }
    out
}

fn put_num(n: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(&(n as u32).to_le_bytes());
}

fn put_text(text: &str, out: &mut Vec<u8>) {
    put_num(text.len(), out);
    out.extend_from_slice(text.as_bytes());
}

fn put_facts(facts: &[Option<Fact>], out: &mut Vec<u8>) {
    put_num(facts.len(), out);
    for fact in facts {
        let Some(Fact {
            lo,
            hi,
            integral,
            nan,
            neg_zero,
        }) = fact
        else {
            out.push(0);
            continue;
        };
        out.push(1 | u8::from(*integral) << 1 | u8::from(*nan) << 2 | u8::from(*neg_zero) << 3);
        out.extend_from_slice(&lo.to_bits().to_le_bytes());
        out.extend_from_slice(&hi.to_bits().to_le_bytes());
    }
}

/// Reads what [`passes`] wrote. (The store hands out no bytes but those it was given.)
struct Read<'b>(&'b [u8]);

impl<'b> Read<'b> {
    fn take(&mut self, n: usize) -> Option<&'b [u8]> {
        let (took, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(took)
    }

    fn num(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn text(&mut self) -> Option<&'b str> {
        let n = self.num()?;
        std::str::from_utf8(self.take(n)?).ok()
    }

    fn float(&mut self) -> Option<f64> {
        let bits = u64::from_le_bytes(self.take(8)?.try_into().ok()?);
        Some(f64::from_bits(bits))
    }

    fn fact(&mut self) -> Option<Option<Fact>> {
        let is = *self.take(1)?.first()?;
        if is == 0 {
            return Some(None);
        }
        Some(Some(Fact {
            lo: self.float()?,
            hi: self.float()?,
            integral: is & 2 != 0,
            nan: is & 4 != 0,
            neg_zero: is & 8 != 0,
        }))
    }

    fn call(&mut self) -> Option<(&'b str, Vec<Option<Fact>>)> {
        let symbol = self.text()?;
        let n = self.num()?;
        let facts = (0..n).map(|_| self.fact()).collect::<Option<_>>()?;
        Some((symbol, facts))
    }
}

/// Where the functions of a program are, by symbol.
#[derive(Default)]
struct Symbols<'f> {
    one: FxHashMap<&'f str, u32>,
    /// All of a symbol that more than one has.
    several: FxHashMap<&'f str, Vec<u32>>,
}

/// [`passes`] of a kept function, its functions by where they are in the program. Of two of one
/// symbol nobody can say which is called: nothing is known of either.
fn read_calls(said: &[u8], at: &Symbols) -> Calls {
    let mut out = Calls::default();
    let mut r = Read(said);
    for _ in 0..r.num().unwrap_or_default() {
        let Some(symbol) = r.text() else { break };
        match at.several.get(symbol) {
            Some(all) => out.taken.extend(all),
            None => out.taken.extend(at.one.get(symbol)),
        }
    }
    while let Some((symbol, facts)) = r.call() {
        match (at.several.get(symbol), at.one.get(symbol)) {
            (Some(all), _) => out.taken.extend(all),
            (None, Some(one)) => out.calls.push((*one, facts)),
            (None, None) => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "passed_tests.rs"]
mod tests;
