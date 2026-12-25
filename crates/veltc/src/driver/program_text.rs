//! What a program is made of as text, for comparing two builds of it: `VELT_PROGRAM_PARTS` (one that
//! took kept functions with one that didn't), `VELT_PROGRAM_VIR` (one that recorded what functions
//! ask with one that didn't).

use velt_build_cache::Key;
use velt_vir::vir::{self, StaticId};

/// Whether a build writes either.
pub(super) fn wanted() -> bool {
    ["VELT_PROGRAM_PARTS", "VELT_PROGRAM_VIR"]
        .iter()
        .any(|v| std::env::var_os(v).is_some())
}

/// `VELT_PROGRAM_PARTS=<file>`: the functions of `program` and its statics whose address counts,
/// by symbol and contents, sorted: what a build that took kept functions must have in common with
/// one that didn't.
pub(super) fn write_parts(program: &vir::Program) {
    let Some(file) = std::env::var_os("VELT_PROGRAM_PARTS") else {
        return;
    };
    let mut lines: Vec<String> = (program.funcs.iter())
        .map(|f| format!("fn {}", f.symbol))
        .collect();
    // Only statics somebody can reach: a pass before the last leaves none, but code that was not
    // lowered makes none of its own constants. Nor a word it shares, or a variable of C: kept code
    // brings those with it (`Code::shared`).
    for (i, _) in program
        .statics
        .iter()
        .enumerate()
        .filter(|(_, s)| !(s.address_free || s.mutable.is_some() || s.symbol.is_some()))
    {
        let of = static_text(program, StaticId(i as u32), 0);
        lines.push(format!("static {of}"));
    }
    lines.sort();
    let _ = std::fs::write(file, lines.join("\n") + "\n");
}

fn static_text(program: &vir::Program, id: StaticId, depth: usize) -> String {
    use vir::Const;
    if depth > 2 {
        return "..".into();
    }
    let s = &program.statics[id.0 as usize];
    let bytes = Key::of(&[&s.bytes]).hex();
    let mut text = format!("{}:{}", s.bytes.len(), &bytes[..12]);
    // In the order of their places: theirs in the list is that of who asked for them first.
    let mut relocs: Vec<_> = s.relocs.iter().collect();
    relocs.sort_by_key(|(at, _)| *at);
    for (at, to) in relocs {
        let to = match to {
            Const::Func(f) => program.funcs[f.0 as usize].symbol.clone(),
            Const::Extern(e) => program.externs[e.0 as usize].symbol.clone(),
            Const::Static(s) => format!("[{}]", static_text(program, *s, depth + 1)),
            other => format!("{other:?}"),
        };
        text.push_str(&format!(" {at}={to}"));
    }
    text
}

/// `VELT_PROGRAM_VIR=<file>`: the functions of `program` with their code, by symbol. What they
/// refer to is by symbol or contents: two builds of one program number it in the order they came
/// to it.
pub(super) fn write_vir(program: &vir::Program) {
    let Some(file) = std::env::var_os("VELT_PROGRAM_VIR") else {
        return;
    };
    let text = program.to_string();
    let mut funcs: Vec<String> = (text.split("\nfn#").skip(1))
        .map(|f| by_name(program, f.split_once(' ').map_or(f, |(_, rest)| rest)))
        .collect();
    funcs.sort();
    let _ = std::fs::write(file, funcs.join("\n"));
}

/// `text` with each number of `program` as what has it.
fn by_name(program: &vir::Program, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('#') {
        let (before, after) = (&rest[..at], &rest[at + 1..]);
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let name = after[..digits].parse().ok().and_then(|n: usize| {
            let kind = before.rsplit(|c: char| !c.is_ascii_alphabetic()).next()?;
            Some(match kind {
                "fn" => program.funcs.get(n)?.symbol.clone(),
                "extern" => program.externs.get(n)?.symbol.clone(),
                "static" => static_text(program, StaticId(n as u32), 0),
                "agg" => {
                    let a = program.aggs.get(n)?;
                    let fields: Vec<_> = a.fields.iter().map(|(_, at)| at).collect();
                    format!("{} {}/{} {fields:?}", a.name, a.size, a.align)
                }
                _ => return None,
            })
        });
        out.push_str(before);
        out.push('#');
        match name {
            Some(name) => out.push_str(&name),
            None => out.push_str(&after[..digits]),
        }
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}
