//! `VELT_KEPT_CHECK=1`: a build that takes no kept function but lowers and compiles each, and
//! compares it with the version it would have taken: its code, its signature and state, what it told
//! and what it asked. It says what differs (`velt: kept check: …`), and leaves nothing for later
//! builds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use velt_build_cache::versions::VersionId;
use velt_codegen_cl::Code;
use velt_vir::vir::ExternFn;

use super::kept_fns::{list, lock, Lowered, EXTRA};
use super::kept_passed::PASSED;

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
            $(if format!("{:?}", was.$part) != format!("{:?}", now.$part)
                && !(stringify!($part) == "externs" && alike(&was.externs) == alike(&now.externs)) {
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

/// The externs without what only says which of several equal declarations the build met first: where
/// a C function is declared, and which access a thread's word is known by.
fn alike(externs: &[ExternFn]) -> BTreeSet<String> {
    let word = |e: &ExternFn| {
        let (_access, word) = e.symbol.strip_prefix("velt_tls_")?.split_once('_')?;
        Some(format!("a thread's word {word}"))
    };
    let whole = |e: &ExternFn| {
        let mut e = e.clone();
        e.c_decl = e.c_decl.map(|_| String::new());
        format!("{e:?}")
    };
    (externs.iter())
        .map(|e| word(e).unwrap_or_else(|| whole(e)))
        .collect()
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
                let id = *fits.get(&m.function)?;
                // The build would have found out that it is passed something else.
                let passed = &self.passes.get(&symbol)?[1];
                let id = self.store.passed_that(id, passed)?;
                Some((symbol, code, m, id))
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
            let of = kept.outside(id).unwrap_or_default();
            if of.signature != m.head {
                says("signature");
            }
            let own = self.extra(m, &symbol, &code).unwrap_or_default();
            let (own, was) = (list(&own), of.frame.and_then(list));
            let part = |of: &Option<Vec<&[u8]>>, i: usize| -> Vec<Vec<u8>> {
                let all = of.iter().flatten().skip(i);
                all.take(if i < EXTRA { 1 } else { usize::MAX })
                    .map(|p| p.to_vec())
                    .collect()
            };
            for (i, what) in [
                (0, "state"),
                (2, "whether it is trivial"),
                (3, "what it passes"),
                (4, "what it is passed"),
                (5, "whether others hold its body"),
                (EXTRA, "statics"),
            ] {
                if part(&own, i) != part(&was, i) {
                    says(what);
                }
            }
            let externs = |of| {
                let bytes = part(of, 1).pop()?;
                Some(alike(&velt_codegen_cl::externs_from_bytes(&bytes)?))
            };
            if externs(&own) != externs(&was) {
                says("externs as lowered");
            }
            let was = codes.get(i).and_then(Code::from_bytes);
            let differs = was.map_or(vec!["code damaged"], |was| parts_differ(was, code));
            differs.into_iter().for_each(&mut says);
            let told: BTreeSet<&[u8]> = m.told.iter().map(text).collect();
            let had: BTreeSet<&[u8]> = kept.told(id, 0).into_iter().flatten().collect();
            for fact in told.symmetric_difference(&had) {
                let now = if told.contains(fact) { "now" } else { "then" };
                says(&format!("told {now} {}", shown(fact)));
            }
            let asked: BTreeSet<(&[u8], &[u8])> = (m.asked.iter())
                .map(|p| self.out.pairs[*p as usize])
                .map(|(q, a)| (text(&q), text(&a)))
                .collect();
            let version = kept.version(id);
            let had: BTreeSet<_> = (version.iter())
                .filter_map(|v| v.passes.first())
                .flat_map(|p| p.asked.iter().copied())
                .filter(|(q, _)| *q != PASSED)
                .collect();
            for pair in asked.symmetric_difference(&had) {
                let now = if asked.contains(pair) { "now" } else { "then" };
                says(&format!("asked {now} {}", shown(pair.0)));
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
