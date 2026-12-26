//! The places in the source that a program's constants spell out where they should be positions
//! (`StaticData::position`): code kept from an earlier build gets the text of a position for the
//! line it is at now, and would show the old one of any other text.

use rustc_hash::FxHashSet;

use crate::fingerprint::operands;
use crate::vir::{Const, Function, Operand, Program, StaticId};

/// Texts that end with `<file>:<line>:<column>` of a place of the function that uses them and are
/// no position: `<function>: <text>`.
pub fn plain_places(program: &Program) -> Vec<String> {
    let mut found = vec![];
    for f in &program.funcs {
        let places: FxHashSet<(u32, u32)> = (f.locs.iter().flatten().flatten())
            .map(|l| (l.line, l.col))
            .collect();
        if places.is_empty() {
            continue;
        }
        for text in texts(program, f) {
            let Some((file, line, column)) = place(&text) else {
                continue;
            };
            let known = program.files.iter().any(|p| p.ends_with(file));
            if known && places.contains(&(line, column)) {
                found.push(format!("{}: {text}", f.symbol));
            }
        }
    }
    found
}

/// The texts `f`'s code reaches other than through a position.
fn texts(program: &Program, f: &Function) -> Vec<String> {
    let mut todo: Vec<StaticId> = vec![];
    for operand in operands(f) {
        if let Operand::Const(Const::Static(s), _) = operand {
            todo.push(*s);
        }
    }
    let mut seen = FxHashSet::default();
    let mut out = vec![];
    while let Some(s) = todo.pop() {
        let Some(data) = program.statics.get(s.0 as usize) else {
            continue;
        };
        if data.position || !seen.insert(s) {
            continue;
        }
        out.extend(String::from_utf8(data.bytes.clone()).ok());
        for (_, target) in &data.relocs {
            if let Const::Static(t) = target {
                todo.push(*t);
            }
        }
    }
    out
}

/// The end of `text` as a file's name, a line and a column.
fn place(text: &str) -> Option<(&str, u32, u32)> {
    let (rest, column) = text.rsplit_once(':')?;
    let (rest, line) = rest.rsplit_once(':')?;
    let file = rest.rsplit([' ', '/', '\\']).next()?;
    (!file.is_empty()).then_some(())?;
    Some((file, line.parse().ok()?, column.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::{
        BasicBlock, Linkage, LocalDecl, Place, Rvalue, SrcLoc, StaticData, Stmt, Terminator, Ty,
    };

    /// `f`, at line 3, naming a string object of `text`.
    fn naming(text: &str, position: bool) -> Program {
        let mut f = Function::new("f".into(), vec![], Ty::Unit, Linkage::Internal);
        f.locals.push(LocalDecl::new(Ty::Ptr, None));
        let object = Operand::Const(Const::Static(StaticId(1)), Ty::Ptr);
        let local = Place::local(crate::vir::Local(0));
        f.blocks.push(BasicBlock {
            stmts: vec![Stmt::Assign(local, Rvalue::Use(object))],
            term: Terminator::Unreachable,
        });
        let at = SrcLoc {
            file: 0,
            line: 3,
            col: 7,
        };
        f.locs = vec![vec![Some(at), None]];
        let bytes = StaticData {
            bytes: text.into(),
            ..StaticData::default()
        };
        let object = StaticData {
            bytes: vec![0; 24],
            relocs: vec![(0, Const::Static(StaticId(0)))],
            position,
            ..StaticData::default()
        };
        Program {
            funcs: vec![f],
            statics: vec![bytes, object],
            files: vec!["/src/a.velt".into()],
            ..Program::default()
        }
    }

    #[test]
    fn a_place_of_the_function_in_a_plain_text_is_found() {
        for text in ["a.velt:3:7", "no way at src/a.velt:3:7"] {
            assert_eq!(plain_places(&naming(text, false)), [format!("f: {text}")]);
            assert!(plain_places(&naming(text, true)).is_empty());
        }
        for text in ["a.velt:3:8", "b.velt:3:7", "3:7", ":3:7", "a.velt:3"] {
            assert!(plain_places(&naming(text, false)).is_empty(), "{text}");
        }
    }
}
