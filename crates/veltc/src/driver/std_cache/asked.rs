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

use std::fmt::Write as _;
use std::path::Path;

use velt_vir::fingerprint::{fingerprint, Canon, Mode};
use velt_vir::{vir, AskedProgram};

use super::key;

pub(in crate::driver) fn wanted() -> bool {
    velt_vir::RECORDS_ASKED && std::env::var_os("VELT_ASKED").is_some()
}

pub(in crate::driver) fn write(program: &vir::Program, asked: AskedProgram) -> Result<(), String> {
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
        velt_opt::optimize(&mut meant, velt_opt::OptLevel::None);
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
    let by: std::collections::HashMap<&str, &vir::Function> = (program.funcs.iter())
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
