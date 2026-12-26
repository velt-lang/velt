//! DWARF line tables for Cranelift code, emitted exactly when the VIR carries source locations
//! (`vir::Program::files`; debug builds and `-g`), like the LLVM backend's `!dbg` metadata.
//!
//! The translator tags every instruction with the location of its VIR statement (a Cranelift
//! `SourceLoc` indexing a per-function table); after compilation, Cranelift reports which code
//! ranges carry which location, and [`FunctionLines`] keeps them as rows. The object has one DWARF 4
//! compile unit: a `DW_TAG_subprogram` per function (name, linkage name, code range, declaration
//! line) and a line program. Debug builds also describe
//! source variables (`vir::LocalDecl::debug`): each has a stack slot keyed by its local
//! (function/mod.rs; its storage, or for a scalar a shadow that every write updates), found in
//! the compiled frame and located relative to the frame pointer, which Cranelift always keeps;
//! `types` builds their DWARF types.
//!
//! - `finished`: a function's part as finished bytes, made by the thread that compiles it;
//! - `unit`: the compile unit those parts are placed in;
//! - `object`: the sections of ELF, Mach-O and COFF objects, with relocations against the
//!   function symbols;
//! - `jit`: an in-memory ELF image with absolute addresses for `velt dev`'s JIT code, announced
//!   to GDB and LLDB through the GDB JIT interface.

use cranelift_codegen::gimli;
use velt_vir::vir::{self, SrcLoc};

mod bytes;
mod finished;
#[cfg(unix)]
pub(crate) mod jit;
pub(crate) mod object;
mod stretches;
mod types;
pub(crate) mod unit;

pub(crate) use finished::finished;
pub(crate) use types::Types;

/// The line information of one compiled function.
pub(crate) struct FunctionLines {
    /// Mangled symbol (`DW_AT_linkage_name`).
    pub symbol: String,
    /// Source-level name (`DW_AT_name`).
    pub name: String,
    pub external: bool,
    /// Code size in bytes.
    pub size: u32,
    /// Declaration: the function's first known location.
    pub decl: Option<SrcLoc>,
    /// Rows by ascending code offset: the location of the code from there on, `None` for code
    /// without one (line 0 for debuggers).
    pub rows: Vec<(u32, Option<SrcLoc>)>,
    /// Where the body starts (the end of the prologue).
    pub body: u32,
    /// The source variables, by local index.
    pub vars: Vec<Variable>,
}

/// A source variable of a compiled function: the stack slot of the local holding it.
pub(crate) struct Variable {
    pub name: String,
    pub debug: vir::LocalDebug,
    /// The local's VIR type (a scalar's encoding).
    pub ty: vir::Ty,
    /// The slot's offset from the frame pointer.
    pub fp_offset: i64,
}

impl FunctionLines {
    /// The lines of `function`, compiled to `code` from a translation whose source location
    /// table is `srclocs`.
    pub(crate) fn new(
        function: &vir::Function,
        code: &cranelift_codegen::CompiledCode,
        srclocs: &[SrcLoc],
    ) -> Option<FunctionLines> {
        let size = code.code_info().total_size;
        let decl = function.first_loc();
        let mut rows: Vec<(u32, Option<SrcLoc>)> = vec![(0, decl)];
        let mut body = None;
        let mut end = 0;
        for range in code.buffer.get_srclocs_sorted() {
            if range.loc.is_default() || range.start >= range.end {
                continue;
            }
            let loc = srclocs.get(range.loc.bits() as usize).copied();
            if range.start > end && end > 0 {
                push_row(&mut rows, end, None);
            }
            if body.is_none() {
                // The prologue keeps its own row even on the same line: debuggers put a
                // function's breakpoint at the start of its second row.
                body = Some(range.start);
                if range.start > 0 {
                    rows.push((range.start, loc));
                } else {
                    rows[0].1 = loc;
                }
            } else {
                push_row(&mut rows, range.start, loc);
            }
            end = range.end;
        }
        if end > 0 && end < size {
            push_row(&mut rows, end, None);
        }
        let mut vars: Vec<(u64, Variable)> = vec![];
        if let Some(frame) = code.buffer.frame_layout() {
            for slot in frame.stackslots.values() {
                let Some(key) = slot.key.map(|k| k.bits()) else {
                    continue;
                };
                let Some(local) = function.locals.get(key as usize) else {
                    continue;
                };
                if let (Some(debug), Some(name)) = (&local.debug, &local.name) {
                    let fp_offset = i64::from(slot.offset) - i64::from(frame.frame_to_fp_offset);
                    let var = Variable {
                        name: name.clone(),
                        debug: (**debug).clone(),
                        ty: local.ty,
                        fp_offset,
                    };
                    vars.push((key, var));
                }
            }
        }
        vars.sort_by_key(|(k, _)| *k);
        let name = velt_vir::mangle::demangle(&function.symbol);
        Some(FunctionLines {
            symbol: function.symbol.clone(),
            // One with a name of Velt's own is visible only where the build cache's objects refer to
            // it, which says nothing of the function.
            external: function.linkage == vir::Linkage::Export
                && !["_V", "_G"].iter().any(|p| function.symbol.starts_with(p)),
            name,
            size,
            decl,
            rows,
            body: body.unwrap_or(0),
            vars: vars.into_iter().map(|(_, v)| v).collect(),
        })
    }
}

impl FunctionLines {
    /// Every place it names.
    pub(crate) fn locs(&self) -> impl Iterator<Item = SrcLoc> + '_ {
        let rows = self.rows.iter().filter_map(|r| r.1);
        let vars = self.vars.iter();
        rows.chain(self.decl).chain(vars.map(|v| v.debug.decl))
    }
}

/// Append a row, merging it with the previous one when it changes nothing.
fn push_row(rows: &mut Vec<(u32, Option<SrcLoc>)>, offset: u32, loc: Option<SrcLoc>) {
    match rows.last_mut() {
        Some(last) if last.0 == offset => last.1 = loc,
        Some(last) if last.1 == loc => {}
        _ => rows.push((offset, loc)),
    }
}

/// Whether code for `triple` gets DWARF variables: its objects carry DWARF (ELF, Mach-O and
/// COFF, `object::add_debug_info`) and its frame pointer has a DWARF number
/// ([`frame_of`]). Only then do described locals need shadow slots.
pub(crate) fn describes_variables(triple: &target_lexicon::Triple) -> bool {
    use target_lexicon::{Architecture as A, BinaryFormat as F};
    matches!(triple.binary_format, F::Elf | F::Macho | F::Coff)
        && matches!(triple.architecture, A::X86_64 | A::Aarch64(_))
}

/// The DWARF number of `triple`'s frame pointer register, which variables are located from; `None`
/// for other architectures (no variables).
pub(crate) fn frame_of(triple: &target_lexicon::Triple) -> Option<gimli::Register> {
    use target_lexicon::Architecture as A;
    match triple.architecture {
        A::X86_64 => Some(gimli::X86_64::RBP),
        A::Aarch64(_) => Some(gimli::AArch64::X29),
        _ => None,
    }
}

/// The scopes of `vars` (sorted by declaration, a scope that ends later first) as source scopes
/// are, nested or apart: a variable declared inside another's scope ends with it at the latest.
/// Lowering gives each variable the end of its own block, but one whose end it does not know
/// (`None`: to the function's end) or gives too late would reach past the block around it, and
/// its lexical block would overlap that block's siblings, which debuggers and `dwarfdump
/// --verify` refuse. Such an end is cut to the enclosing scope's.
fn nested_scopes<'a>(vars: impl Iterator<Item = &'a vir::LocalDebug>) -> Vec<vir::LocalDebug> {
    let mut scopes: Vec<vir::LocalDebug> = vec![];
    // The scopes around the variable at hand, outermost first (indices into `scopes`).
    let mut open: Vec<usize> = vec![];
    for v in vars {
        let mut v = v.clone();
        while open.last().is_some_and(|&o| !declared_in(&scopes[o], &v)) {
            open.pop();
        }
        if let Some(outer) = open.last().and_then(|&o| scopes[o].end) {
            if v.end.is_none_or(|end| at(end) > at(outer)) {
                v.end = Some(outer);
            }
        }
        if !v.param {
            open.push(scopes.len());
        }
        scopes.push(v);
    }
    scopes
}

/// Whether `inner` is declared in `outer`'s scope: in its file, from its declaration's line on
/// and before its end.
fn declared_in(outer: &vir::LocalDebug, inner: &vir::LocalDebug) -> bool {
    outer.decl.file == inner.decl.file
        && outer.decl.line <= inner.decl.line
        && outer.end.is_none_or(|end| at(inner.decl) < at(end))
}

/// The located code of a function, prepared for [`scope_ranges`].
struct ScopeCode {
    /// The code from the first located instruction to the function's end, cut where the source
    /// position changes. Code without a location (the few bytes between two located
    /// instructions) goes with the code before it: on its own it would cut the scope of every
    /// variable declared above it in two, and a function of n declarations in a row would need
    /// n² ranges.
    pieces: Vec<Piece>,
    /// Where the stretches of `pieces` start (and the end of the last): in a stretch, (file,
    /// line) never goes back, so the pieces of a range of lines are found by bisection.
    /// Statements in a row are one stretch; a loop's header after its body starts another.
    stretches: Vec<usize>,
    /// The stretches by the lines they cover.
    index: stretches::StretchIndex,
    /// The function's size.
    size: u32,
}

struct Piece {
    start: u32,
    /// (file, line).
    at: (u32, u32),
    col: u32,
}

impl ScopeCode {
    fn new(f: &FunctionLines) -> ScopeCode {
        let mut pieces: Vec<Piece> = vec![];
        let mut stretches = vec![0];
        for (k, &(start, loc)) in f.rows.iter().enumerate() {
            let end = f.rows.get(k + 1).map_or(f.size, |r| r.0);
            let Some(loc) = loc.filter(|_| start < end) else {
                continue;
            };
            let at = (loc.file, loc.line);
            match pieces.last() {
                Some(last) if last.at == at && last.col == loc.col => continue,
                Some(last) if at < last.at => stretches.push(pieces.len()),
                _ => {}
            }
            let col = loc.col;
            pieces.push(Piece { start, at, col });
        }
        stretches.push(pieces.len());
        let bounds: Vec<_> = (stretches.windows(2))
            .map(|w| (w[0] < w[1]).then(|| (pieces[w[0]].at, pieces[w[1] - 1].at)))
            .collect();
        ScopeCode {
            index: stretches::StretchIndex::new(&bounds),
            pieces,
            stretches,
            size: f.size,
        }
    }

    /// Where piece `i` ends.
    fn end(&self, i: usize) -> u32 {
        self.pieces.get(i + 1).map_or(self.size, |p| p.start)
    }
}

/// The code ranges (offsets in the function) where `var` is in scope: code located from its
/// declaration line (a whole line in one block: debuggers make a breakpoint location per block
/// a line's code is in) up to the end of its block. `None` when that is the whole function
/// (params, variables of the function's own block declared at its start). The work is per
/// stretch of `code`, not per row: a function of n declarations in a row has n variables and
/// some 10 n rows.
fn scope_ranges(code: &ScopeCode, var: &vir::LocalDebug) -> Option<Vec<(u32, u32)>> {
    if var.param {
        return None;
    }
    let file = var.decl.file;
    let mut ranges: Vec<(u32, u32)> = vec![];
    // The pieces `from..to` are in scope.
    let mut add = |from: usize, to: usize| {
        if from >= to {
            return;
        }
        let (start, end) = (code.pieces[from].start, code.end(to - 1));
        match ranges.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => ranges.push((start, end)),
        }
    };
    // Only code at the lines from the declaration to the block's end can be in scope.
    let last = var.end.map_or((file, u32::MAX), |end| (file, end.line));
    for s in code.index.overlapping((file, var.decl.line), last) {
        let (first, pieces) = (
            code.stretches[s],
            &code.pieces[code.stretches[s]..code.stretches[s + 1]],
        );
        let before = |at: (u32, u32)| first + pieces.partition_point(|p| p.at < at);
        let from = before((file, var.decl.line));
        match var.end {
            None => add(from, first + pieces.partition_point(|p| p.at.0 <= file)),
            Some(end) => {
                // The lines before the block's last, then the code of that line before its end.
                let last_line = before((file, end.line));
                add(from, last_line);
                let after = first + pieces.partition_point(|p| p.at <= (file, end.line));
                for i in last_line.max(from)..after {
                    if code.pieces[i].col < end.col {
                        add(i, i + 1);
                    }
                }
            }
        }
    }
    let whole = (ranges.is_empty() && code.size == 0) || ranges == [(0, code.size)];
    (!whole).then_some(ranges)
}

/// How many scope ranges the variables of `f` may have together: in proportion to its code, so
/// the debug info of a function stays linear in its size. Scopes are a few ranges each unless
/// the code is laid out far from source order; a variable whose ranges no longer fit is shown
/// in the scope around it instead (from before its declaration, as params are).
fn scope_range_budget(f: &FunctionLines) -> usize {
    64 + 4 * f.rows.len()
}

/// A source position, ordered.
fn at(l: SrcLoc) -> (u32, u32) {
    (l.line, l.col)
}

/// The end of a variable's scope, ordered (`None`, the function's end, is last).
fn end_key(v: &vir::LocalDebug) -> (bool, (u32, u32)) {
    (v.end.is_none(), v.end.map_or((0, 0), at))
}

/// Whether `outer`'s scope holds `inner`'s (both in one file).
fn holds(outer: &vir::LocalDebug, inner: &vir::LocalDebug) -> bool {
    outer.decl.file == inner.decl.file
        && outer.decl.line <= inner.decl.line
        && end_key(inner) <= end_key(outer)
}

/// Where the compiler runs, as the units' compilation directory.
fn current_dir() -> String {
    std::env::current_dir()
        .map(|p| p.display().to_string().replace('\\', "/"))
        .unwrap_or_default()
}

/// `(file name, directory)` of a source path: relative paths are relative to the current
/// directory (where the compiler ran), absolute ones stand alone (as in the LLVM backend).
fn file_and_directory(path: &str, cwd: &str) -> (String, String) {
    let path = path.replace('\\', "/");
    let absolute = path.starts_with('/') || path.get(1..3).is_some_and(|s| s == ":/");
    match path.rsplit_once('/') {
        Some((dir, name)) if absolute => (name.to_string(), dir.to_string()),
        _ if absolute => (path, String::new()),
        _ => (path, cwd.to_string()),
    }
}

#[cfg(test)]
mod scope_tests {
    use super::{declared_in, nested_scopes};
    use velt_vir::vir::{DebugTyId, LocalDebug, SrcLoc};

    fn var(line: u32, end: Option<(u32, u32)>) -> LocalDebug {
        LocalDebug {
            decl: SrcLoc {
                file: 1,
                line,
                col: 11,
            },
            end: end.map(|(line, col)| SrcLoc { file: 1, line, col }),
            ty: DebugTyId(0),
            by_ref: false,
            param: false,
        }
    }

    fn ends(vars: &[LocalDebug]) -> Vec<Option<(u32, u32)>> {
        (nested_scopes(vars.iter()).iter())
            .map(|v| v.end.map(|e| (e.line, e.col)))
            .collect()
    }

    /// A variable without an end of its own (its block was left out of the code, so lowering
    /// never met it), declared inside a block that ends, ends with that block: left to the
    /// function's end it would overlap what follows the block (#3184's `mayPark`: `gave`,
    /// declared in `root`'s block).
    #[test]
    fn a_variable_ends_with_the_scope_it_is_declared_in() {
        let (root, gave) = (var(250, Some((283, 4))), var(262, None));
        assert_eq!(ends(&[root, gave]), [Some((283, 4)), Some((283, 4))]);
        // An end past the enclosing one is cut too; one before it is kept.
        let (outer, late, inner) = (
            var(10, Some((20, 4))),
            var(12, Some((30, 2))),
            var(13, Some((15, 6))),
        );
        assert_eq!(
            ends(&[outer, late, inner]),
            [Some((20, 4)), Some((20, 4)), Some((15, 6))]
        );
    }

    /// What is declared after a scope's end is not in it: its own end stays, the function's end
    /// too.
    #[test]
    fn a_variable_declared_after_a_scope_is_apart_from_it() {
        let (first, after, body) = (
            var(10, Some((20, 4))),
            var(22, Some((40, 2))),
            var(45, None),
        );
        assert_eq!(
            ends(&[first.clone(), after.clone(), body]),
            [Some((20, 4)), Some((40, 2)), None]
        );
        assert!(!declared_in(&first, &after));
        // In the function's own block: whatever follows is inside it.
        let (whole, inside) = (var(3, None), var(8, Some((9, 2))));
        assert_eq!(ends(&[whole, inside]), [None, Some((9, 2))]);
    }

    /// Every two scopes are nested or apart, whatever ends lowering gave.
    #[test]
    fn scopes_never_cross() {
        let ends_given = [None, Some((14, 2)), Some((30, 2)), Some((18, 6)), None];
        let mut vars = vec![];
        for (i, a) in ends_given.iter().enumerate() {
            for (j, b) in ends_given.iter().enumerate() {
                vars.push(var(10 + (i * 5 + j) as u32, *a));
                vars.push(var(10 + (i * 5 + j) as u32, *b));
            }
        }
        // As `build_unit` sorts them: by declaration, a later end first.
        vars.sort_by_key(|v| {
            (
                v.decl.line,
                std::cmp::Reverse((v.end.is_none(), v.end.map_or((0, 0), |e| (e.line, e.col)))),
            )
        });
        let scopes = nested_scopes(vars.iter());
        let end = |v: &LocalDebug| v.end.map_or((u32::MAX, 0), |e| (e.line, e.col));
        for (i, a) in scopes.iter().enumerate() {
            for b in &scopes[i + 1..] {
                let apart = (b.decl.line, b.decl.col) >= end(a);
                let nested = end(b) <= end(a);
                assert!(apart || nested, "{a:?} and {b:?} cross");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::file_and_directory;

    #[test]
    fn paths() {
        assert_eq!(
            file_and_directory("/usr/lib/a.velt", "/w"),
            ("a.velt".into(), "/usr/lib".into())
        );
        assert_eq!(
            file_and_directory("C:\\x\\b.velt", "C:/w"),
            ("b.velt".into(), "C:/x".into())
        );
        assert_eq!(
            file_and_directory("examples/foo.velt", "/w"),
            ("examples/foo.velt".into(), "/w".into())
        );
    }
}

/// `s` as a DWARF string, which is NUL-terminated: a NUL inside it (a quoted field name such as
/// `"a\u0000b"` that ends up in a function's name) is written `\0`.
fn dwarf_str(s: &str) -> String {
    s.replace('\0', "\\0")
}

#[cfg(test)]
mod dwarf_str_tests {
    #[test]
    fn a_nul_is_escaped() {
        assert_eq!(super::dwarf_str("a\0b"), "a\\0b");
        assert_eq!(super::dwarf_str("plain"), "plain");
    }
}
