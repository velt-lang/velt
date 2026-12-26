//! Does what a function asked while it was lowered decide its code (#5249)? What keeping compiled
//! functions from one build for another rests on: two programs whose answers are the same must
//! lower a function to the same code.
//!
//! `VELT_ASKED=<dir>` writes a file per program, a line per function:
//! `<symbol> <the program's own: why> <print of its code> <print of what it asked> <print of what
//! it told the counted types>`, the code `-` in the passes that only find those types, and with
//! `VELT_ASKED_TEXTS=1` each text by its print under `<dir>/texts` (5 MB a program).
//! `VELT_ASKED_NAME` names the file, else its contents do. `scripts/asked.py` compares the programs.
//! `VELT_ASKED_OPTIMIZED=1` prints the code as the debug optimizer leaves it, which is what is
//! compiled: it looks at a function's callers and callees too, which no question covers.
//! For a compiler built with debug assertions or with the cargo feature `asked`; any other refuses.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use velt_vir::fingerprint::{fingerprint, Canon, Mode};
use velt_vir::{vir, AskedProgram, FnAsked};

use super::key;

pub(in crate::driver) fn wanted() -> bool {
    velt_vir::RECORDS_ASKED && std::env::var_os("VELT_ASKED").is_some()
}

pub(in crate::driver) fn write(
    program: &vir::Program,
    mut asked: AskedProgram,
) -> Result<(), String> {
    let Some(dir) = std::env::var_os("VELT_ASKED") else {
        return Ok(());
    };
    if !velt_vir::RECORDS_ASKED {
        return Err("VELT_ASKED needs a velt built with the cargo feature `asked`".into());
    }
    let dir = Path::new(&dir);
    let texts = dir.join("texts");
    let said = |e: std::io::Error| format!("cannot write below {}: {e}", dir.display());
    std::fs::create_dir_all(&texts).map_err(said)?;
    let with_texts = std::env::var_os("VELT_ASKED_TEXTS").is_some();
    let keep = |text: &str| {
        let print = format!("{:032x}", fingerprint(text));
        let at = texts.join(&print);
        if with_texts && !at.exists() {
            std::fs::write(at, text).map_err(said)?;
        }
        Ok::<_, String>(print)
    };
    // A table that is one per program is meant by what it is, not by what it holds here.
    let mut meant = program.clone();
    if std::env::var_os("VELT_ASKED_OPTIMIZED").is_some() {
        let mut timings = velt_opt::PassTimings::new();
        let passed = velt_opt::Passed::by(&meant);
        // What callers pass a function is a question too, which lowering doesn't ask.
        for f in &mut asked.functions {
            let said = passed.said(&f.symbol);
            if !said.is_empty() {
                f.questions.push(format!("passed {said:?}"));
            }
        }
        let inlined =
            velt_opt::optimize_debug_noting(&mut meant, &Default::default(), passed, &mut timings);
        hand_on(&mut asked.functions, &inlined);
    }
    for (i, role) in &asked.statics {
        if let Some(s) = meant.statics.get_mut(*i as usize) {
            (s.bytes, s.relocs) = (role.clone().into_bytes(), vec![]);
        }
    }
    // A layout is its size and fields: what it is called for dumps is no code.
    meant.aggs.iter_mut().for_each(|a| a.name.clear());
    let program = &meant;
    let canon = Canon::new(program, Mode::Link);
    let by: HashMap<&str, &vir::Function> = (program.funcs.iter())
        .map(|f| (f.symbol.as_str(), f))
        .collect();
    let mut lines = String::new();
    for a in &asked.functions {
        let Some(f) = by.get(a.symbol.as_str()).filter(|f| !f.blocks.is_empty()) else {
            continue;
        };
        // The attributes a whole program shows are not part of the code (`key::Assumed`).
        let code = key::Code::of(f, &canon, key::Assumed::Conservative);
        let code = keep(&(code.text + "\n" + &code.attrs))?;
        let questions = keep(&a.questions.join("\n"))?;
        let own = a.own.as_deref().unwrap_or("-").replace([' ', '\n'], "_");
        let told = keep(&a.told.join("\n"))?;
        let _ = writeln!(lines, "{} {own} {code} {questions} {told}", a.symbol);
    }
    for a in asked.earlier.iter().flatten() {
        let questions = keep(&a.questions.join("\n"))?;
        let own = a.own.as_deref().unwrap_or("-").replace([' ', '\n'], "_");
        let told = keep(&a.told.join("\n"))?;
        let _ = writeln!(lines, "{} {own} - {questions} {told}", a.symbol);
    }
    let name = match std::env::var("VELT_ASKED_NAME") {
        Ok(name) => format!("{name}.asked"),
        Err(_) => format!("{:032x}.asked", fingerprint(&lines)),
    };
    std::fs::write(dir.join(name), lines).map_err(said)
}

/// A caller's code depends on what each function inlined into it asked, and on what those had
/// inlined: their questions are the caller's too, after its own, and one that is never kept makes
/// the caller so.
fn hand_on(functions: &mut [FnAsked], inlined: &[(String, Vec<String>)]) {
    let at: HashMap<String, usize> = (functions.iter().enumerate())
        .map(|(i, f)| (f.symbol.clone(), i))
        .collect();
    let mut into: HashMap<usize, Vec<usize>> = HashMap::new();
    for (caller, callees) in inlined {
        let Some(&caller) = at.get(caller) else {
            continue;
        };
        let callees = callees.iter().filter_map(|c| at.get(c).copied());
        into.entry(caller).or_default().extend(callees);
    }
    let own: Vec<_> = functions.iter().map(|f| f.own.clone()).collect();
    let questions: Vec<_> = functions.iter().map(|f| f.questions.clone()).collect();
    for &caller in into.keys() {
        let (mut seen, mut work) = (HashSet::from([caller]), into[&caller].clone());
        // In the order they were inlined.
        work.reverse();
        let mut has: HashSet<String> = questions[caller].iter().cloned().collect();
        while let Some(f) = work.pop() {
            if !seen.insert(f) {
                continue;
            }
            work.extend(into.get(&f).into_iter().flatten().rev());
            let into = &mut functions[caller];
            if let (None, Some(why)) = (&into.own, &own[f]) {
                into.own = Some(format!("one inlined is never kept: {why}"));
            }
            for q in &questions[f] {
                if has.insert(q.clone()) {
                    into.questions.push(q.clone());
                }
            }
        }
    }
}
