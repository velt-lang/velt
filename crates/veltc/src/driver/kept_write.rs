//! What a build leaves for later ones: the versions of the functions it made, and which of those it
//! found it took (`kept_fns.rs`).

use std::collections::HashMap;

use velt_build_cache::versions::{Numbered, Pair, Text, VersionId, Writer};
use velt_codegen_cl::Code;
use velt_vir::MadeFunction;

use super::kept_fns::{joined, lock, Lowered};
use super::kept_passed::PASSED;
use super::piece;

impl Lowered {
    /// What is kept of the function `made` beside its signature and code: its state, the externs
    /// it names, whether it is trivial, what it passes, what it is passed, and the names of its
    /// statics. `None`: an extern of a kind no native program has.
    pub(super) fn extra(&self, made: &MadeFunction, symbol: &str, code: &Code) -> Option<Vec<u8>> {
        let externs = velt_codegen_cl::externs_to_bytes(&made.externs)?;
        let trivial = vec![1; usize::from(self.trivial.contains(symbol))];
        let [passes, passed] = self.passes.get(symbol)?;
        let own = [&made.frame, &externs, &trivial, passes, passed];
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
    pub(super) fn write(self, made: Vec<(String, Code)>) {
        let of: HashMap<&str, _> = (self.out.made.iter())
            .map(|m| (m.symbol.as_str(), m))
            .collect();
        let piece = self.store.piece.is_some();
        let mut writer = Writer::new();
        let texts: Vec<Text> = self.out.texts.iter().map(|t| writer.text(t)).collect();
        let text = |n: &u32| texts[*n as usize];
        let pairs: Vec<Pair> = (self.out.pairs.iter())
            .map(|(q, a)| writer.pair(text(q), text(a)))
            .collect();
        for (symbol, code) in &made {
            let (Some(made), Some(bytes)) = (of.get(symbol.as_str()), code.to_bytes()) else {
                continue;
            };
            if piece && !piece::belongs(made, &self.out) {
                continue;
            }
            let mut asked: Vec<Pair> = made.asked.iter().map(|p| pairs[*p as usize]).collect();
            // Two versions may differ in this alone.
            if let Some([_, passed]) = self.passes.get(symbol).filter(|p| !p[1].is_empty()) {
                let passed = (writer.text(PASSED), writer.text(passed));
                asked.push(writer.pair(passed.0, passed.1));
            }
            let told: Vec<Text> = made.told.iter().map(text).collect();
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
        for mark in self.marked().filter(|_| !piece) {
            let asked: Vec<Pair> = mark.asked.iter().map(|p| pairs[*p as usize]).collect();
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
        self.cache.keep_versions(&self.scope, &writer);
    }
}
