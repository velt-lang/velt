//! Does what a function asked while it was lowered decide its code (#5249)? What keeping compiled
//! functions from one build for another rests on: two programs whose answers are the same must
//! lower a function to the same code.
//!
//! `VELT_ASKED=<dir>` writes a file per program, a line per function:
//! `<symbol> <the program's own: why> <print of its code> <print of what it asked> <print of what
//! it told the counted types>`, the code `-` in the passes that only find those types, and with
//! `VELT_ASKED_TEXTS=1` each text by its print under `<dir>/texts` (5 MB a program).
//! `VELT_ASKED_NAME` names the file, else its contents do. `scripts/asked.py` compares the programs.
//! For a compiler built with debug assertions or with the cargo feature `asked`; any other refuses.

use std::fmt::Write as _;
use std::path::Path;

use velt_vir::fingerprint::{fingerprint, Canon, Mode};
use velt_vir::{vir, AskedProgram};

use super::key;

pub(in crate::driver) fn wanted() -> bool {
    velt_vir::RECORDS_ASKED && std::env::var_os("VELT_ASKED").is_some()
}

/// The functions of another program, `<path>.book` for `VELT_ASKED_FROM=<path>`, that
/// may stand for this one's (velt_vir lower/keep/).
pub(in crate::driver) fn from() -> Option<std::rc::Rc<velt_vir::AskedBook>> {
    let path = std::env::var_os("VELT_ASKED_FROM")?;
    velt_vir::AskedBook::from_bytes(&std::fs::read(Path::new(&path).with_extension("book")).ok()?)
        .map(std::rc::Rc::new)
}

/// `VELT_CODES=<file>`: a line per function of the program, its symbol and a print of all of it, to
/// compare two builds of one program whose functions have other numbers.
fn write_codes(program: &vir::Program) -> Result<(), String> {
    let Some(file) = std::env::var_os("VELT_CODES") else {
        return Ok(());
    };
    // A table's entries are added as they are needed: their order means nothing.
    let mut program = program.clone();
    (program.statics.iter_mut()).for_each(|s| s.relocs.sort_by_key(|r| r.0));
    let program = &program;
    let canon = Canon::new(program, Mode::Link);
    let at = |l: &vir::SrcLoc| {
        let file = program.files.get(l.file as usize);
        format!("{}:{}:{}", file.map_or("?", |f| f), l.line, l.col)
    };
    let texts = std::env::var_os("VELT_CODES_TEXTS").map(std::path::PathBuf::from);
    let mut lines = vec![];
    for f in &program.funcs {
        let mut text = canon.text(f);
        let flags = (
            f.is_poll,
            f.cold,
            f.rare,
            f.inline,
            f.linkage,
            &f.param_attrs,
        );
        let _ = write!(text, "\n{flags:?} {}", f.inline_calls.len());
        for l in &f.locals {
            let debug = l.debug.as_ref().map(|d| {
                let ty = &program.debug_ty(d.ty).name;
                (at(&d.decl), d.end.as_ref().map(at), ty, d.by_ref, d.param)
            });
            let _ = write!(text, "\n{:?} {debug:?}", l.name);
        }
        for l in f.locs.iter().flatten() {
            let _ = write!(text, "\n{:?}", l.as_ref().map(at));
        }
        lines.push(format!("{} {:032x}", f.symbol, fingerprint(&text)));
        if let Some(dir) = &texts {
            let name: String = f.symbol.chars().take(200).collect();
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(name), text);
        }
    }
    lines.sort();
    std::fs::write(file, lines.join("\n")).map_err(|e| e.to_string())
}

pub(in crate::driver) fn write(program: &vir::Program, asked: AskedProgram) -> Result<(), String> {
    write_codes(program)?;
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
    let mut passes = vec![];
    let last = std::mem::take(&mut lines);
    for a in &asked.earlier {
        for a in a {
            let questions = keep(&a.questions.join("\n"))?;
            let own = a.own.as_deref().unwrap_or("-").replace([' ', '\n'], "_");
            let told = keep(&a.told.join("\n"))?;
            let _ = writeln!(lines, "{} {own} - {questions} {told}", a.symbol);
        }
        passes.push(std::mem::take(&mut lines));
    }
    passes.push(last);
    let lines = passes.concat();
    let name = match std::env::var("VELT_ASKED_NAME") {
        Ok(name) => format!("{name}.asked"),
        Err(_) => format!("{:032x}.asked", fingerprint(&lines)),
    };
    let at = dir.join(name);
    std::fs::write(at.with_extension("book"), asked.book.to_bytes()).map_err(said)?;
    std::fs::write(at, lines).map_err(said)
}
