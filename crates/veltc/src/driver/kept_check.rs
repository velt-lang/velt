//! `VELT_KEPT_CHECK=1`: a build that takes no kept function but lowers and compiles each, and
//! compares it with the version it would have taken: its code, its signature and state, what it told
//! and what it asked. It says what differs (`velt: kept check: …`), and leaves nothing for later
//! builds; with `VELT_KEPT_STRICT=1` it stops, with the first function that differs and the first line
//! in which it does. `VELT_KEPT_CHECK=leave`: it leaves the functions no version of which fits, so that
//! programs built one after another compare what each has of the others.
//!
//! What differs is told by names and layouts: no version holds a number of the program it was made in.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use velt_build_cache::versions::VersionId;
use velt_codegen_cl::Code;
use velt_vir::vir::ExternFn;

use super::kept_fns::{list, lock, Lowered, EXTRA};
use super::kept_passed::PASSED;

pub(super) struct Check {
    /// The versions the build would have taken, by the name of the function.
    pub fits: Mutex<HashMap<Vec<u8>, VersionId>>,
    /// The functions without one are left for later builds.
    pub leaves: bool,
}

pub(super) fn wanted() -> Option<Check> {
    let how = std::env::var_os("VELT_KEPT_CHECK")?;
    let leaves = how == "leave";
    (leaves || how == "1").then(|| Check {
        fits: Mutex::default(),
        leaves,
    })
}

/// The first line in which two texts differ.
fn first_line(was: &str, now: &str) -> String {
    let (mut a, mut b) = (was.lines(), now.lines());
    let mut n = 0;
    loop {
        n += 1;
        let (a, b) = (a.next(), b.next());
        if a != b || a.is_none() {
            let line = |l: Option<&str>| {
                let l = l.map_or("nothing", str::trim);
                l.chars().take(200).collect::<String>()
            };
            return format!("line {n}: then {}, now {}", line(a), line(b));
        }
    }
}

/// Machine code, 16 bytes to a line after their offset.
fn hex(bytes: &[u8]) -> String {
    let line = |(n, l): (usize, &[u8])| {
        let bytes: String = l.iter().map(|b| format!(" {b:02x}")).collect();
        format!("{:#x}:{bytes}\n", n * 16)
    };
    bytes.chunks(16).enumerate().map(line).collect()
}

/// The parts of two versions' code that differ, wherever the definition is.
fn parts_differ(was: Code, now: Code) -> Vec<String> {
    let mut out = vec![];
    macro_rules! compare {
        ($($part:ident)*) => {
            // Every part by name: a new one doesn't compile until it is here.
            let Code { line: _, $($part: _),* } = &was;
            $(if format!("{:?}", was.$part) != format!("{:?}", now.$part)
                && !(stringify!($part) == "externs" && alike(&was.externs) == alike(&now.externs)) {
                let line = match stringify!($part) {
                    "bytes" => first_line(&hex(&was.bytes), &hex(&now.bytes)),
                    _ => first_line(&format!("{:#?}", was.$part), &format!("{:#?}", now.$part)),
                };
                out.push(format!("{}, {line}", stringify!($part)));
            })*
        };
    }
    compare! {
        shape baseline moves bytes align relocs symbols shapes externs data positions shared
        tables unwind sites pad_returns lines
    }
    if !now.moves && was.line != now.line {
        out.push(format!("line: then {}, now {}", was.line, now.line));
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
    /// Compares the functions `made`, by symbol, with the versions that fit, and gives back those
    /// that have none. With `VELT_KEPT_STRICT` one that differs is an error.
    pub(super) fn check(
        &self,
        made: Vec<(String, Code)>,
        check: &Check,
    ) -> Result<Vec<(String, Code)>, String> {
        let fits = lock(&check.fits);
        // A test has the code of the functions of this name another (debug assertions only).
        let spoilt = std::env::var("VELT_KEPT_SPOIL").unwrap_or_default();
        let spoilt = spoilt.strip_prefix("code of ");
        let spoilt = spoilt.filter(|_| cfg!(debug_assertions));
        let mut rest = vec![];
        let kept = &self.store.kept;
        let of: HashMap<&str, _> = (self.out.made.iter())
            .map(|m| (m.symbol.as_str(), m))
            .collect();
        let pairs: Vec<_> = (made.into_iter())
            .filter_map(|(symbol, mut code)| {
                let fits = || {
                    let m = *of.get(symbol.as_str())?;
                    let id = *fits.get(&m.function)?;
                    // The build would have found out that it is passed something else.
                    let passed = &self.passes.get(&symbol)?[1];
                    Some((m, self.store.passed_that(id, passed)?))
                };
                let Some((m, id)) = fits() else {
                    rest.push((symbol, code));
                    return None;
                };
                if spoilt.is_some_and(|s| symbol.contains(s)) {
                    code.bytes.iter_mut().take(1).for_each(|b| *b ^= 1);
                }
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
                let (was, now) = (shown(of.signature), shown(&m.head));
                says(&format!("signature: then {was}, now {now}"));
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
                let (was, now) = (part(&was, i), part(&own, i));
                if was != now {
                    let lines = |of: Vec<Vec<u8>>| -> String {
                        of.iter().map(|t| shown(t) + "\n").collect()
                    };
                    says(&format!("{what}, {}", first_line(&lines(was), &lines(now))));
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
            let differs = was.map_or(vec!["code damaged".into()], |was| parts_differ(was, code));
            differs.iter().for_each(|d| says(d));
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
        let first = differ.iter().next();
        let first = first.map(|(symbol, what)| format!("`{symbol}` differs: {}", what[0]));
        for (symbol, what) in differ {
            let more = what.len().saturating_sub(6);
            let what = what.iter().take(6).cloned().collect::<Vec<_>>();
            eprintln!(
                "velt: kept check differs: {symbol}: {}, {more} more",
                what.join("; ")
            );
        }
        match first.filter(|_| std::env::var_os("VELT_KEPT_STRICT").is_some()) {
            Some(first) => Err(format!("the kept version of {first}")),
            None => Ok(rest),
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
