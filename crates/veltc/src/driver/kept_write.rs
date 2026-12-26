//! What a build leaves of the functions it made for later ones (kept_fns.rs).

use std::collections::HashMap;

use velt_build_cache::versions::{Numbered, Pair, Text, VersionId, Writer};
use velt_build_cache::Key;
use velt_codegen_cl::Code;
use velt_vir::{KeptAndMade, MadeFunction};

use super::kept_fns::{joined, lock, Lowered};
use super::kept_passed::PASSED;

impl Lowered {
    /// What is kept of the function `made` beside its signature and code: its state, the externs
    /// it names, whether it is trivial, what it passes, what it is passed, whether others hold its
    /// body, and the names of its statics. `None`: an extern of a kind no native program has.
    pub(super) fn extra(&self, made: &MadeFunction, symbol: &str, code: &Code) -> Option<Vec<u8>> {
        let externs = velt_codegen_cl::externs_to_bytes(&made.externs)?;
        let trivial = vec![1; usize::from(self.trivial.contains(symbol))];
        let [passes, passed] = self.passes.get(symbol)?;
        let small = vec![1; usize::from(self.small.contains(symbol))];
        let own = [&made.frame, &externs, &trivial, passes, passed, &small];
        Some(joined(own.into_iter().chain(&code.tables)))
    }

    /// Note which versions were taken: those that no build takes go first when the store is full.
    /// `VELT_KEPT_LATER`: as a build so many minutes from now does.
    pub(super) fn note_uses(&self) {
        let later = std::env::var("VELT_KEPT_LATER").ok();
        let later = later.and_then(|l| l.parse().ok()).unwrap_or(0);
        let found = lock(&self.store.found);
        let used: Vec<VersionId> = (self.out.taken.iter())
            .map(|(_, n)| found[*n as usize])
            .collect();
        (self.cache).note_uses(&self.store.kept, &used, later);
    }

    /// Leave the functions made, by symbol, for later builds.
    pub(super) fn write(self, made: &[(String, Code)]) {
        let own = |m: &MadeFunction| !(m.of_std && self.store.std.is_some());
        let marks: Vec<_> = self.marked().collect();
        self.write_to(&self.scope, made, own, &marks);
        if let Some(std) = &self.store.std {
            self.write_to(std, made, |m| m.of_std, &[]);
        }
    }

    /// Leave those of `made` that are `wanted`, and `marks`, in `scope`.
    fn write_to(
        &self,
        scope: &Key,
        made: &[(String, Code)],
        wanted: impl Fn(&MadeFunction) -> bool,
        marks: &[&velt_vir::NeverKept],
    ) {
        let of: HashMap<&str, _> = (self.out.made.iter())
            .filter(|m| wanted(m))
            .map(|m| (m.symbol.as_str(), m))
            .collect();
        let mut writer = Writer::new();
        let mut texts = Texts {
            of: &self.out,
            texts: vec![None; self.out.texts.len()],
            pairs: vec![None; self.out.pairs.len()],
        };
        for (symbol, code) in made {
            let (Some(made), Some(bytes)) = (of.get(symbol.as_str()), code.to_bytes()) else {
                continue;
            };
            let mut asked = texts.pairs(&made.asked, &mut writer);
            // Two versions may differ in this alone.
            if let Some([_, passed]) = self.passes.get(symbol).filter(|p| !p[1].is_empty()) {
                let passed = (writer.text(PASSED), writer.text(passed));
                asked.push(writer.pair(passed.0, passed.1));
            }
            let told: Vec<Text> = (made.told.iter())
                .map(|t| texts.text(*t, &mut writer))
                .collect();
            let calls: Vec<Text> = (code.callees())
                .map(|(s, _)| writer.text(s.as_bytes()))
                .collect();
            let Some(frame) = self.extra(made, symbol, code) else {
                continue;
            };
            let version = Numbered {
                function: writer.text(&made.function),
                asked: &asked,
                told: &told,
                calls: &calls,
                signature: writer.text(&made.head),
                frame: Some(writer.text(&frame)),
                code: &bytes,
            };
            writer.add_numbered(&version);
        }
        for mark in marks {
            let asked = texts.pairs(&mark.asked, &mut writer);
            let (function, signature) = (writer.text(&mark.function), writer.text(&[]));
            writer.add_numbered(&Numbered {
                function,
                asked: &asked,
                told: &[],
                calls: &[],
                signature,
                frame: None,
                code: &[],
            });
        }
        self.cache.keep_versions(scope, &writer);
    }
}

/// The questions, answers and facts of a build as one writer has them: those it needs.
struct Texts<'a> {
    of: &'a KeptAndMade,
    texts: Vec<Option<Text>>,
    pairs: Vec<Option<Pair>>,
}

impl Texts<'_> {
    fn text(&mut self, n: u32, writer: &mut Writer) -> Text {
        let n = n as usize;
        *self.texts[n].get_or_insert_with(|| writer.text(&self.of.texts[n]))
    }

    fn pairs(&mut self, asked: &[u32], writer: &mut Writer) -> Vec<Pair> {
        let mut out = Vec::with_capacity(asked.len());
        for &p in asked {
            let pair = self.pairs[p as usize].unwrap_or_else(|| {
                let (q, a) = self.of.pairs[p as usize];
                let (q, a) = (self.text(q, writer), self.text(a, writer));
                writer.pair(q, a)
            });
            self.pairs[p as usize] = Some(pair);
            out.push(pair);
        }
        out
    }
}
