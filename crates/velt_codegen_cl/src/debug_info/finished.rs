//! A function's debug information as finished bytes ([`CodeLines`]): made once, by the thread that
//! compiles the function, and placed in the object, or in every later one when the function is
//! kept (`crate::kept`).

use std::cmp::Reverse;

use cranelift_codegen::gimli;
use velt_vir::vir::{self, SrcLoc};

use super::bytes::{Bytes, Kind};
use super::types::{number, Types};
use super::{end_key, holds, nested_scopes, scope_range_budget, scope_ranges, ScopeCode};
use super::{FunctionLines, Variable};
use crate::kept::{CodeLines, Hole, Placed, TypeName};

/// The line program's parameters, in its header and in how [`sequence`] steps.
pub(super) const LINE_BASE: i64 = -5;
pub(super) const LINE_RANGE: i64 = 14;
pub(super) const OPCODE_BASE: i64 = 13;

/// `lines`, whose locations index `files`, as finished bytes. `start`: where the function's
/// definition starts, which the lines in that file are counted from, so that they hold when it
/// moves. `frame`: the frame pointer register (variables are described only with one).
pub(crate) fn finished(
    lines: &FunctionLines,
    files: &[String],
    start: SrcLoc,
    types: &Types<'_>,
    frame: Option<gimli::Register>,
) -> CodeLines {
    let mut out = CodeLines::default();
    let mut own = Files::default();
    let mut e = Bytes::default();
    e.kind(match lines.decl {
        Some(_) => Kind::Function,
        None => Kind::FunctionNowhere,
    });
    e.string(&lines.name);
    e.string(&lines.symbol);
    e.byte(u8::from(lines.external));
    e.hole(Hole::Address(0));
    e.uleb(lines.size.into());
    // The frame base is what the frame pointer holds.
    match frame {
        Some(frame) => e.raw(&[1, gimli::DW_OP_reg0.0 + frame.0 as u8]),
        None => e.byte(0),
    }
    if let Some(decl) = lines.decl {
        e.hole(Hole::File(own.of(decl)));
        declared(&mut e, decl, start);
    }
    if frame.is_some() && !lines.vars.is_empty() {
        out.ranges = variables(&mut e, lines, start, types, (&mut out.types, &mut own));
    }
    e.end();
    out.entry = e.0;
    out.sequence = sequence(lines, start, &mut own);
    let path = |&f: &u32| files.get(f as usize).cloned().unwrap_or_default();
    out.files = own.0.iter().map(path).collect();
    out
}

/// The numbers in the program of the files a function names.
#[derive(Default)]
struct Files(Vec<u32>);

impl Files {
    fn of(&mut self, loc: SrcLoc) -> u32 {
        let known = self.0.iter().position(|&f| f == loc.file);
        known.unwrap_or_else(|| {
            self.0.push(loc.file);
            self.0.len() - 1
        }) as u32
    }
}

/// The variables of `lines`, as children of its entry `e`; the ranges of their blocks.
///
/// A variable is in scope from its declaration to the end of its block: source ranges that nest
/// (blocks do), so each variable's lexical block goes inside the one of the innermost variable
/// whose range holds its own. Debuggers expect sibling blocks not to overlap.
fn variables(
    e: &mut Bytes,
    lines: &FunctionLines,
    start: SrcLoc,
    types: &Types<'_>,
    (names, files): (&mut Vec<TypeName>, &mut Files),
) -> Placed {
    let mut lists = Bytes::default();
    let mut vars: Vec<&Variable> = lines.vars.iter().collect();
    // Those of another file (of a function put into this one) come last: their lines say nothing
    // about where this file's are.
    vars.sort_by_key(|v| {
        let (decl, last) = (v.debug.decl, Reverse(end_key(&v.debug)));
        (!v.debug.param, decl.file != start.file, decl.line, last)
    });
    let scopes = nested_scopes(vars.iter().map(|v| &v.debug));
    // The scopes around the variable at hand, and whether each has a block of its own.
    let mut open: Vec<(&vir::LocalDebug, bool)> = vec![];
    let code = ScopeCode::new(lines);
    let mut budget = scope_range_budget(lines);
    let close = |e: &mut Bytes, (_, block): (&vir::LocalDebug, bool)| {
        if block {
            e.end();
        }
    };
    for (v, scope) in vars.into_iter().zip(&scopes) {
        while let Some(last) = open.pop_if(|(o, _)| !holds(o, scope)) {
            close(e, last);
        }
        let ranges = scope_ranges(&code, scope).filter(|r| r.len() <= budget);
        // No code is in its scope (its block was left out of the code: a branch of a condition
        // known when compiling): nowhere to show it.
        if ranges.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        if let Some(ranges) = &ranges {
            budget -= ranges.len();
            e.kind(Kind::Block);
            e.hole(Hole::Ranges(lists.len()));
            for &(begin, end) in ranges {
                lists.hole(Hole::Address(begin));
                lists.hole(Hole::Address(end));
            }
            lists.raw(&[0; 16]);
        }
        if !scope.param {
            open.push((scope, ranges.is_some()));
        }
        variable(e, v, start, types, (names, files));
    }
    while let Some(last) = open.pop() {
        close(e, last);
    }
    lists.0
}

fn variable(
    e: &mut Bytes,
    v: &Variable,
    start: SrcLoc,
    types: &Types<'_>,
    (names, files): (&mut Vec<TypeName>, &mut Files),
) {
    e.kind(match v.debug.param {
        true => Kind::Param,
        false => Kind::Variable,
    });
    e.string(&v.name);
    // A local holding the variable by reference holds a pointer: the value is the pointee, in
    // its natural representation.
    let held = (!v.debug.by_ref).then_some(v.ty);
    let name = types.name(v.debug.ty, held);
    e.hole(Hole::Type(number(names, name)));
    let mut location = Bytes::default();
    location.byte(gimli::DW_OP_fbreg.0);
    location.sleb(v.fp_offset);
    if v.debug.by_ref {
        location.byte(gimli::DW_OP_deref.0);
    }
    e.uleb(location.len().into());
    e.raw(&location.0.bytes);
    e.hole(Hole::File(files.of(v.debug.decl)));
    declared(e, v.debug.decl, start);
}

/// The line of a declaration at `at`.
fn declared(e: &mut Bytes, at: SrcLoc, start: SrcLoc) {
    match at.file == start.file {
        true => e.hole(Hole::Line(below(at, start))),
        false => e.uleb(at.line.into()),
    }
}

/// How many lines `at` is below `start`.
fn below(at: SrcLoc, start: SrcLoc) -> i32 {
    (i64::from(at.line) - i64::from(start.line)) as i32
}

/// A line of the program: one the function doesn't move with, or one of its own file.
#[derive(Clone, Copy)]
enum Line {
    Fixed(i32),
    /// This far below where the definition starts.
    Below(i32),
}

/// The function's sequence of the line program: its rows, the prologue's end marked.
fn sequence(lines: &FunctionLines, start: SrcLoc, files: &mut Files) -> Placed {
    let mut b = Bytes::default();
    // DW_LNE_set_address, 9 bytes long.
    b.raw(&[0, 9, gimli::DW_LNE_set_address.0]);
    b.hole(Hole::Address(0));
    // What the program's state is so far. No file has been set: the first row sets one.
    let (mut at, mut file, mut line, mut column) = (0u32, None, Line::Fixed(1), 0u32);
    for &(offset, loc) in &lines.rows {
        if let Some(l) = loc {
            let f = files.of(l);
            if file != Some(f) {
                b.op(gimli::DW_LNS_set_file);
                b.hole(Hole::File(f));
                file = Some(f);
            }
        }
        // Code without a location is line 0.
        let (to, col) = match loc {
            None => (Line::Fixed(0), 0),
            Some(l) if l.file == start.file => (Line::Below(below(l, start)), l.col),
            Some(l) => (Line::Fixed(l.line as i32), l.col),
        };
        if col != column {
            b.op(gimli::DW_LNS_set_column);
            b.uleb(col.into());
            column = col;
        }
        if offset == lines.body && offset > 0 {
            b.op(gimli::DW_LNS_set_prologue_end);
        }
        let down = match (line, to) {
            (Line::Fixed(from), Line::Fixed(to)) | (Line::Below(from), Line::Below(to)) => {
                i64::from(to) - i64::from(from)
            }
            (Line::Fixed(from), Line::Below(to)) => {
                b.op(gimli::DW_LNS_advance_line);
                b.hole(Hole::Down(to.wrapping_sub(from)));
                0
            }
            (Line::Below(from), Line::Fixed(to)) => {
                b.op(gimli::DW_LNS_advance_line);
                b.hole(Hole::Up(to.wrapping_sub(from)));
                0
            }
        };
        let mut down = down;
        if !(LINE_BASE..LINE_BASE + LINE_RANGE).contains(&down) {
            b.op(gimli::DW_LNS_advance_line);
            b.sleb(down);
            down = 0;
        }
        let mut on = i64::from(offset - at);
        let special = |on: i64| OPCODE_BASE + (down - LINE_BASE) + LINE_RANGE * on;
        if special(on) > 255 {
            b.op(gimli::DW_LNS_advance_pc);
            b.uleb(on as u64);
            on = 0;
        }
        b.byte(special(on) as u8);
        (at, line) = (offset, to);
    }
    b.op(gimli::DW_LNS_advance_pc);
    b.uleb(u64::from(lines.size.saturating_sub(at)));
    b.raw(&[0, 1, gimli::DW_LNE_end_sequence.0]);
    b.0
}
