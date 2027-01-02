//! The compile unit of an object, DWARF 4: the finished parts of its functions ([`CodeLines`]) and
//! of the types they name, one after another, with what only the object knows written in.

use cranelift_codegen::gimli::write::{Address, Sections, Writer};
use cranelift_codegen::gimli::{self, SectionId};
use cranelift_module::FuncId;
use rustc_hash::FxHashMap;
use velt_vir::vir;

use super::bytes::{
    abbreviations, fill_leb, width, Bytes, Kind, FILE_BYTES, LINE_BYTES, STEP_BYTES,
};
use super::dwarf_str;
use super::finished::{LINE_BASE, LINE_RANGE, OPCODE_BASE};
use super::types::{Node, Types};
use crate::kept::{CodeLines, Hole, Placed};
use crate::CodegenResult;

/// The operands of the line program's standard opcodes, 1 to 12.
const OPERANDS: [u8; 12] = [0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1];
const PRODUCER: &[u8] = b"velt (cranelift)\0";
const MAX_FILES: usize = 1 << (7 * FILE_BYTES);

/// Whether `p` holds together, in a function of `files` files, `types` types and `ranges` bytes of
/// ranges.
pub(crate) fn check(p: &Placed, files: usize, types: usize, ranges: usize) -> Result<(), String> {
    let mut next = 0;
    for (at, hole) in &p.holes {
        let known = match *hole {
            Hole::Address(_) | Hole::Line(_) | Hole::Down(_) | Hole::Up(_) => true,
            Hole::File(n) => (n as usize) < files,
            Hole::Own(n) => (n as usize) < p.bytes.len(),
            Hole::Type(n) => (n as usize) < types,
            Hole::Ranges(n) => (n as usize) < ranges,
        };
        let at = *at as usize;
        if !known || at < next || at + width(hole) > p.bytes.len() {
            return Err(format!("{hole:?} at {at}"));
        }
        next = at + width(hole);
    }
    Ok(())
}

/// A function of the unit.
pub(crate) struct Described {
    pub id: FuncId,
    /// Its code's size.
    pub size: u32,
    /// Which of the program's it is.
    #[cfg_attr(not(unix), allow(dead_code))] // Only the JIT's debug information asks (`jit`).
    pub func: vir::FuncId,
    /// The line its definition starts at, which the lines in its own file are counted from.
    pub line: u32,
}

/// What a relocation, or the JIT's address, fills later.
enum Open {
    /// Function `.0`'s address plus `.1`.
    Address(u32, u32),
    /// This offset in the functions' ranges.
    Ranges(u32),
}

/// A section's part of the unit: bytes, and what is open in them, in order.
#[derive(Default)]
struct Part {
    bytes: Vec<u8>,
    open: Vec<(usize, Open)>,
}

/// The functions placed so far.
#[derive(Default)]
pub(crate) struct Unit {
    pub functions: Vec<Described>,
    sequences: Part,
    entries: Part,
    ranges: Part,
    files: FxHashMap<String, u32>,
    paths: Vec<String>,
    /// Where each type is in `entries`.
    types: FxHashMap<Node, u32>,
    /// What the root entry says, as the size of what comes before `entries` depends on it.
    root: Root,
}

struct Root {
    name: String,
    dir: String,
}

impl Default for Root {
    fn default() -> Self {
        Root {
            name: "<velt>".into(),
            dir: super::current_dir(),
        }
    }
}

impl Root {
    /// The bytes of the unit before its first child: its header and the root entry.
    fn size(&self) -> usize {
        let strings = dwarf_str(&self.name).len() + dwarf_str(&self.dir).len() + 2;
        11 + 1 + PRODUCER.len() + 2 + strings + 8 + 4 + 4
    }
}

impl Unit {
    /// The unit of `program`. An `optimized` one is to give away: it doesn't say where it was built,
    /// and a debugger looks for its files from the directory it is started in.
    pub(crate) fn of(program: &vir::Program, optimized: bool) -> Unit {
        let mut unit = Unit::default();
        if optimized {
            unit.root.dir = ".".into();
        }
        if let Some(name) = program.files.first() {
            unit.root.name.clone_from(name);
        }
        unit
    }

    /// Place `lines`, those of `function`.
    pub(crate) fn place(
        &mut self,
        function: Described,
        lines: &CodeLines,
        types: &Types<'_>,
    ) -> CodegenResult<()> {
        let mut numbers = Vec::with_capacity(lines.files.len());
        for path in &lines.files {
            numbers.push(match self.files.get(path) {
                Some(&n) => n,
                None => {
                    self.paths.push(path.clone());
                    // DWARF 4 counts files from 1.
                    let n = self.paths.len() as u32;
                    self.files.insert(path.clone(), n);
                    n
                }
            });
        }
        if self.paths.len() >= MAX_FILES {
            return Err(format!("codegen: more than {MAX_FILES} source files"));
        }
        let nodes: Vec<Node> = lines.types.iter().map(|t| Node::Named(*t)).collect();
        self.place_types(&nodes, types)?;
        let types: Option<Vec<u32>> = nodes.iter().map(|n| self.types.get(n).copied()).collect();
        let known = Known {
            function: self.functions.len() as u32,
            files: &numbers,
            types: &types.ok_or("ICE: a type that wasn't placed")?,
            ranges: self.ranges.bytes.len() as u32,
            before: self.root.size() as u32,
            line: function.line.into(),
        };
        put(&mut self.sequences, &lines.sequence, &known);
        put(&mut self.entries, &lines.entry, &known);
        put(&mut self.ranges, &lines.ranges, &known);
        self.functions.push(function);
        Ok(())
    }

    /// Place `nodes` and all they are made of that aren't there yet.
    fn place_types(&mut self, nodes: &[Node], types: &Types<'_>) -> CodegenResult<()> {
        let mut todo: Vec<Node> = nodes.iter().rev().copied().collect();
        // References to types that come later: where, and to which.
        let mut later: Vec<(usize, Node)> = vec![];
        let before = self.root.size() as u32;
        while let Some(node) = todo.pop() {
            if self.types.contains_key(&node) {
                continue;
            }
            let ty = types.describe(node);
            let ty = ty.ok_or("codegen: the program doesn't describe a kept variable's type")?;
            let start = self.entries.bytes.len();
            self.types.insert(node, before + start as u32);
            let known = Known {
                function: 0,
                files: &[],
                types: &vec![0; ty.types.len()],
                ranges: 0,
                before,
                line: 0,
            };
            put(&mut self.entries, &ty.entry, &known);
            for (at, hole) in &ty.entry.holes {
                if let Hole::Type(n) = hole {
                    later.push((start + *at as usize, ty.types[*n as usize]));
                }
            }
            todo.extend(ty.types.iter().rev());
        }
        for (at, key) in later {
            let place = self
                .types
                .get(&key)
                .ok_or("ICE: a type that wasn't placed")?;
            self.entries.bytes[at..at + 4].copy_from_slice(&place.to_le_bytes());
        }
        Ok(())
    }

    /// Write the unit to `sections`; function `i` is at `address(i)`.
    pub(crate) fn write<W: Writer>(
        &self,
        sections: &mut Sections<W>,
        address: &dyn Fn(usize) -> Address,
    ) -> gimli::write::Result<()> {
        sections.debug_abbrev.write(&abbreviations())?;

        let w = &mut sections.debug_ranges.0;
        for (i, f) in self.functions.iter().enumerate() {
            w.write_address(address(i), 8)?;
            w.write_address(plus(address(i), f.size), 8)?;
        }
        w.write(&[0; 16])?;
        let ranges = w.len();
        self.ranges.write(w, address, ranges)?;

        let header = self.line_header();
        let w = &mut sections.debug_line.0;
        // The length of what follows it, the version, the length of the rest of the header.
        w.write_u32((2 + 4 + header.len() + self.sequences.bytes.len()) as u32)?;
        w.write_u16(4)?;
        w.write_u32(header.len() as u32)?;
        w.write(&header)?;
        self.sequences.write(w, address, ranges)?;

        let w = &mut sections.debug_info.0;
        // Its length, without the length itself; a last byte ends the root's children.
        w.write_u32((self.root.size() + self.entries.bytes.len() + 1 - 4) as u32)?;
        w.write_u16(4)?;
        w.write_offset(0, SectionId::DebugAbbrev, 4)?;
        w.write_u8(8)?;
        w.write_u8(Kind::Unit as u8)?;
        w.write(PRODUCER)?;
        w.write_u16(gimli::DW_LANG_C.0)?;
        for s in [&self.root.name, &self.root.dir] {
            w.write(dwarf_str(s).as_bytes())?;
            w.write_u8(0)?;
        }
        w.write_u64(0)?;
        w.write_offset(0, SectionId::DebugRanges, 4)?;
        w.write_offset(0, SectionId::DebugLine, 4)?;
        debug_assert_eq!(w.len(), self.root.size());
        self.entries.write(w, address, ranges)?;
        w.write_u8(0)
    }

    /// The line program's header after its length: the parameters, the directories, the files.
    fn line_header(&self) -> Vec<u8> {
        let mut b = Bytes::default();
        // Instructions of 1 byte and one operation, each row a statement.
        b.raw(&[1, 1, 1]);
        b.raw(&[LINE_BASE as i8 as u8, LINE_RANGE as u8, OPCODE_BASE as u8]);
        b.raw(&OPERANDS);
        let mut dirs: Vec<String> = vec![];
        let mut files = Bytes::default();
        for path in &self.paths {
            let (name, dir) = super::file_and_directory(path, &self.root.dir);
            let known = dirs.iter().rposition(|d| *d == dir);
            let dir = known.unwrap_or_else(|| {
                dirs.push(dir);
                dirs.len() - 1
            });
            files.string(&name);
            // Its directory, counted from 1; no time and no size.
            files.uleb(dir as u64 + 1);
            files.raw(&[0, 0]);
        }
        for dir in &dirs {
            // An empty name would end the list.
            b.string(if dir.is_empty() { "." } else { dir });
        }
        b.byte(0);
        b.raw(&files.0.bytes);
        b.byte(0);
        b.0.bytes
    }
}

/// What the holes of a part stand for.
struct Known<'a> {
    function: u32,
    files: &'a [u32],
    types: &'a [u32],
    /// Where the function's ranges start among all functions'.
    ranges: u32,
    /// The bytes of the unit before `entries`.
    before: u32,
    /// The line the function's definition starts at.
    line: i64,
}

fn four(to: &mut [u8], at: usize, n: u32) {
    to[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

/// Append `part` to `to`, with what is known written in.
fn put(to: &mut Part, part: &Placed, known: &Known) {
    let start = to.bytes.len();
    to.bytes.extend_from_slice(&part.bytes);
    for &(at, hole) in &part.holes {
        let at = start + at as usize;
        let bytes = &mut to.bytes;
        let mut leb = |width, n| fill_leb(&mut bytes[at..at + width], n);
        match hole {
            Hole::Address(plus) => to.open.push((at, Open::Address(known.function, plus))),
            Hole::Ranges(n) => to.open.push((at, Open::Ranges(known.ranges + n))),
            Hole::Own(n) => four(&mut to.bytes, at, known.before + start as u32 + n),
            Hole::Type(n) => four(&mut to.bytes, at, known.types[n as usize]),
            Hole::File(n) => leb(FILE_BYTES, known.files[n as usize].into()),
            Hole::Line(n) => leb(LINE_BYTES, known.line + i64::from(n)),
            Hole::Down(n) => leb(STEP_BYTES, known.line + i64::from(n)),
            Hole::Up(n) => leb(STEP_BYTES, i64::from(n) - known.line),
        }
    }
}

impl Part {
    /// Write the part; the functions' ranges start at `ranges` in their section.
    fn write<W: Writer>(
        &self,
        w: &mut W,
        address: &dyn Fn(usize) -> Address,
        ranges: usize,
    ) -> gimli::write::Result<()> {
        let mut done = 0;
        for (at, open) in &self.open {
            w.write(&self.bytes[done..*at])?;
            done = at
                + match open {
                    Open::Address(i, by) => {
                        w.write_address(plus(address(*i as usize), *by), 8)?;
                        8
                    }
                    Open::Ranges(n) => {
                        w.write_offset(ranges + *n as usize, SectionId::DebugRanges, 4)?;
                        4
                    }
                };
        }
        w.write(&self.bytes[done..])
    }
}

/// `a` plus `by` bytes.
fn plus(a: Address, by: u32) -> Address {
    match a {
        Address::Constant(c) => Address::Constant(c + u64::from(by)),
        Address::Symbol { symbol, addend } => Address::Symbol {
            symbol,
            addend: addend + i64::from(by),
        },
    }
}
