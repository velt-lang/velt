//! `VELT_KEPT_CHECK=1`: a build that takes no kept function but lowers and compiles each, and
//! compares it with the version it would have taken: its code, its signature and state, what it told
//! and what it asked. It says what differs (`velt: kept check: …`), and leaves nothing for later
//! builds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use velt_build_cache::versions::VersionId;
use velt_codegen_cl::Code;

use super::kept_fns::{lock, Lowered};

/// The versions the build would have taken, by the name of the function.
pub(super) type Fits = Mutex<HashMap<Vec<u8>, VersionId>>;

pub(super) fn wanted() -> Option<Fits> {
    let on = std::env::var_os("VELT_KEPT_CHECK").is_some_and(|v| v == "1");
    on.then(Mutex::default)
}

/// The parts of two versions' code that differ, wherever the definition is.
fn parts_differ(was: Code, now: Code) -> Vec<&'static str> {
    let mut out = vec![];
    macro_rules! compare {
        ($($part:ident)*) => {
            // Every part by name: a new one doesn't compile until it is here.
            let Code { line: _, $($part: _),* } = &was;
            $(if format!("{:?}", was.$part) != format!("{:?}", now.$part) {
                out.push(stringify!($part));
            })*
        };
    }
    compare! {
        shape baseline moves bytes align relocs symbols shapes externs data positions shared
        tables unwind sites pad_returns lines
    }
    if !now.moves && was.line != now.line {
        out.push("line");
    }
    if std::env::var_os("VELT_KEPT_CHECK_WHOLE").is_some() && !out.is_empty() {
        eprintln!("was {was:?}\nnow {now:?}");
    }
    out
}

impl Lowered {
    /// Compares the functions `made`, by symbol, with the versions `fits`.
    pub(super) fn check(&self, made: Vec<(String, Code)>, fits: &Fits) {
        let fits = lock(fits);
        let kept = &self.store.kept;
        let of: HashMap<&str, _> = (self.out.made.iter())
            .map(|m| (m.symbol.as_str(), m))
            .collect();
        let pairs: Vec<_> = (made.into_iter())
            .filter_map(|(symbol, code)| {
                let m = *of.get(symbol.as_str())?;
                Some((symbol, code, m, *fits.get(&m.function)?))
            })
            .collect();
        let ids: Vec<VersionId> = pairs.iter().map(|p| p.3).collect();
        let codes = kept.codes(&ids);
        let text = |n: &u32| self.out.texts[*n as usize].as_slice();
        let mut differ: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let compared = pairs.len();
        for (i, (symbol, code, m, id)) in pairs.into_iter().enumerate() {
            let mut says = |what: &str| {
                differ
                    .entry(symbol.clone())
                    .or_default()
                    .push(what.to_string())
            };
            let extra = self.extra(m, &symbol, &code);
            let own = extra.as_deref().map(|e| (&m.head[..], Some(e)));
            if own.is_none() || own != kept.outside(id).map(|(head, extra, _)| (head, extra)) {
                says("signature, state or statics");
            }
            let was = codes.get(i).and_then(Code::from_bytes);
            let differs = was.map_or(vec!["code damaged"], |was| parts_differ(was, code));
            differs.into_iter().for_each(&mut says);
            let told: BTreeSet<&[u8]> = m.told.iter().map(text).collect();
            let had: BTreeSet<&[u8]> = kept.told(id, 0).into_iter().flatten().collect();
            for fact in told.symmetric_difference(&had) {
                says(&format!("told {}", shown(fact)));
            }
            let asked: BTreeSet<(&[u8], &[u8])> = (m.asked.iter())
                .map(|p| self.out.pairs[*p as usize])
                .map(|(q, a)| (text(&q), text(&a)))
                .collect();
            let version = kept.version(id);
            let had: BTreeSet<_> = (version.iter())
                .filter_map(|v| v.passes.first())
                .flat_map(|p| p.asked.iter().copied())
                .collect();
            for (question, _) in asked.symmetric_difference(&had) {
                says(&format!("asked {}", shown(question)));
            }
        }
        eprintln!(
            "velt: kept check: {compared} compared, {} differ",
            differ.len()
        );
        for (symbol, what) in differ {
            let more = what.len().saturating_sub(6);
            let what = what.iter().take(6).cloned().collect::<Vec<_>>();
            eprintln!(
                "velt: kept check differs: {symbol}: {}, {more} more",
                what.join("; ")
            );
        }
    }
}

/// The readable part of a name in bytes.
fn shown(bytes: &[u8]) -> String {
    let printed = |b: &u8| match b {
        b' '..=b'~' => char::from(*b),
        _ => '.',
    };
    bytes.iter().take(160).map(printed).collect()
}
