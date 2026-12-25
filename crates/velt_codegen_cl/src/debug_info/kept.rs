//! The debug information of kept functions (`crate::kept`) as finished bytes: made once, when a
//! function is compiled, and placed in every later object. Building it anew was more than half of
//! what an object of kept functions cost.
//!
//! A function's part is its sequence of the line program and its entry in `.debug_info`, in which
//! only the function's address and its files' numbers are open ([`Placed`]). They go into a
//! compile unit of their own beside the program's ([`KeptUnit`]), whose file list grows as they
//! come. The unit is DWARF 4 as [`super::build_unit`]'s. A kept function's variables aren't
//! described: their types are laid out as each program has them.

use cranelift_codegen::gimli::write::{Address, Sections, Writer};
use cranelift_codegen::gimli::{self, SectionId};
use cranelift_module::FuncId;
use rustc_hash::FxHashMap;
use velt_vir::vir::SrcLoc;

use super::object::RelocWriter;
use super::{dwarf_str, FunctionLines};
use crate::kept::{CodeLines, Placed};

/// The line program's parameters, in its header and in how [`sequence`] steps.
const LINE_BASE: i64 = -5;
const LINE_RANGE: i64 = 14;
const OPCODE_BASE: i64 = 13;
/// The operands of the standard opcodes, 1 to 12.
const OPERANDS: [u8; 12] = [0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1];

/// The abbreviations of the unit: itself, a function, and one without a known line.
const UNIT: u8 = 1;
const FUNCTION: u8 = 2;
const FUNCTION_NOWHERE: u8 = 3;

/// A file number takes this many bytes, whatever it is, so that it can be written in place.
const FILE_BYTES: usize = 3;
const MAX_FILES: usize = 1 << (7 * FILE_BYTES);

/// `lines`, whose locations index `files`, as finished bytes.
pub(crate) fn finished(lines: &FunctionLines, files: &[String]) -> CodeLines {
    let mut out = CodeLines::default();
    // The numbers of the files here.
    let mut own: Vec<u32> = vec![];
    let mut file = |loc: SrcLoc| {
        let known = own.iter().position(|&f| f == loc.file);
        known.unwrap_or_else(|| {
            own.push(loc.file);
            out.files
                .push(files.get(loc.file as usize).cloned().unwrap_or_default());
            own.len() - 1
        }) as u32
    };
    let mut e = Bytes::default();
    e.0.bytes.push(match lines.decl {
        Some(_) => FUNCTION,
        None => FUNCTION_NOWHERE,
    });
    e.string(&lines.name);
    e.string(&lines.symbol);
    e.address();
    e.uleb(lines.size.into());
    if let Some(decl) = lines.decl {
        e.file(file(decl));
        e.uleb(decl.line.into());
    }
    out.entry = e.0;
    out.sequence = sequence(lines, &mut file);
    out
}

/// The function's sequence: the rows [`super::build_unit`] gives gimli.
fn sequence(lines: &FunctionLines, file_of: &mut dyn FnMut(SrcLoc) -> u32) -> Placed {
    let mut b = Bytes::default();
    // DW_LNE_set_address, 9 bytes long.
    b.0.bytes.extend([0, 9, gimli::DW_LNE_set_address.0]);
    b.address();
    // What the program's state is so far. No file has been set: the first row sets one.
    let (mut at, mut file, mut line, mut column) = (0u32, None, 1i64, 0u32);
    for &(offset, loc) in &lines.rows {
        if let Some(l) = loc {
            let f = file_of(l);
            if file != Some(f) {
                b.op(gimli::DW_LNS_set_file);
                b.file(f);
                file = Some(f);
            }
        }
        // Code without a location is line 0.
        let (to, col) = loc.map_or((0, 0), |l| (i64::from(l.line), l.col));
        if col != column {
            b.op(gimli::DW_LNS_set_column);
            b.uleb(col.into());
            column = col;
        }
        if offset == lines.body && offset > 0 {
            b.op(gimli::DW_LNS_set_prologue_end);
        }
        let mut down = to - line;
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
        b.0.bytes.push(special(on) as u8);
        (at, line) = (offset, to);
    }
    b.op(gimli::DW_LNS_advance_pc);
    b.uleb(u64::from(lines.size.saturating_sub(at)));
    b.0.bytes.extend([0, 1, gimli::DW_LNE_end_sequence.0]);
    b.0
}

#[derive(Default)]
struct Bytes(Placed);

impl Bytes {
    fn op(&mut self, op: gimli::DwLns) {
        self.0.bytes.push(op.0);
    }

    fn string(&mut self, s: &str) {
        self.0.bytes.extend(dwarf_str(s).as_bytes());
        self.0.bytes.push(0);
    }

    fn uleb(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.bytes.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.bytes.push(v as u8);
    }

    fn sleb(&mut self, mut v: i64) {
        loop {
            let byte = v as u8 & 0x7f;
            v >>= 7;
            let done = (v == 0 && byte & 0x40 == 0) || (v == -1 && byte & 0x40 != 0);
            self.0.bytes.push(if done { byte } else { byte | 0x80 });
            if done {
                return;
            }
        }
    }

    /// Room for the function's address.
    fn address(&mut self) {
        self.0.address = self.0.bytes.len() as u32;
        self.0.bytes.extend([0; 8]);
    }

    /// Room for the number of file `file` of the function's.
    fn file(&mut self, file: u32) {
        self.0.files.push((self.0.bytes.len() as u32, file));
        self.0.bytes.extend([0; FILE_BYTES]);
    }
}

/// Whether `p` holds together, in a function of `files` files.
pub(crate) fn check(p: &Placed, files: usize) -> Result<(), String> {
    let len = p.bytes.len() as u64;
    let past = |at: u32, width: usize| u64::from(at) + width as u64 > len;
    if past(p.address, 8) {
        return Err("a line table without an address".into());
    }
    for &(at, file) in &p.files {
        if past(at, FILE_BYTES) || file as usize >= files {
            return Err(format!("file {file} of {files} at {at}"));
        }
    }
    Ok(())
}

/// The compile unit of the kept functions placed so far.
#[derive(Default)]
pub(crate) struct KeptUnit {
    /// Each function, with its code's size.
    pub functions: Vec<(FuncId, u32)>,
    sequences: Vec<u8>,
    entries: Vec<u8>,
    /// Per function: where its address goes in `sequences` and in `entries`.
    addresses: Vec<(usize, usize)>,
    files: FxHashMap<String, u32>,
    paths: Vec<String>,
}

impl KeptUnit {
    /// Place `lines`, those of `id`, whose code is `size` bytes.
    pub(crate) fn place(&mut self, id: FuncId, size: u32, lines: &CodeLines) -> Result<(), String> {
        let mut numbers = [0u32; 8];
        let mut more = vec![];
        let numbers = match numbers.get_mut(..lines.files.len()) {
            Some(few) => few,
            None => {
                more.resize(lines.files.len(), 0);
                &mut more[..]
            }
        };
        for (path, number) in lines.files.iter().zip(&mut *numbers) {
            *number = match self.files.get(path) {
                Some(&n) => n,
                None => {
                    self.paths.push(path.clone());
                    // DWARF 4 counts files from 1.
                    let n = self.paths.len() as u32;
                    self.files.insert(path.clone(), n);
                    n
                }
            };
        }
        if self.paths.len() >= MAX_FILES {
            return Err(format!("more than {MAX_FILES} source files"));
        }
        let sequence = put(&mut self.sequences, &lines.sequence, numbers);
        let entry = put(&mut self.entries, &lines.entry, numbers);
        self.addresses.push((sequence, entry));
        self.functions.push((id, size));
        Ok(())
    }

    /// Append the unit to `sections`; the address of `functions[i]` is symbol `first + i`.
    pub(super) fn write(
        &self,
        sections: &mut Sections<RelocWriter>,
        first: usize,
    ) -> gimli::write::Result<()> {
        if self.functions.is_empty() {
            return Ok(());
        }
        let symbol = |i: usize, addend: u32| Address::Symbol {
            symbol: first + i,
            addend: addend.into(),
        };
        let cwd = super::current_dir();
        let abbreviations = sections.debug_abbrev.len();
        sections.debug_abbrev.write(&abbreviation_table())?;

        let ranges = sections.debug_ranges.len();
        for (i, &(_, size)) in self.functions.iter().enumerate() {
            let w = &mut sections.debug_ranges;
            w.write_address(symbol(i, 0), 8)?;
            w.write_address(symbol(i, size), 8)?;
        }
        sections.debug_ranges.write(&[0; 16])?;

        let lines = sections.debug_line.len();
        let header = self.line_header(&cwd);
        let w = &mut sections.debug_line;
        // The length of what follows it, the version, the length of the rest of the header.
        w.write_u32((2 + 4 + header.len() + self.sequences.len()) as u32)?;
        w.write_u16(4)?;
        w.write_u32(header.len() as u32)?;
        w.write(&header)?;
        let places = self.addresses.iter().enumerate();
        w.write_placed(&self.sequences, places.map(|(i, a)| (a.0, symbol(i, 0))))?;

        let start = sections.debug_info.len();
        let w = &mut sections.debug_info;
        w.write_u32(0)?;
        w.write_u16(4)?;
        w.write_offset(abbreviations, SectionId::DebugAbbrev, 4)?;
        w.write_u8(8)?;
        w.write_u8(UNIT)?;
        w.write(b"velt (cranelift)\0")?;
        w.write_u16(gimli::DW_LANG_C.0)?;
        w.write(b"std and packages\0")?;
        w.write(dwarf_str(&cwd).as_bytes())?;
        w.write_u8(0)?;
        w.write_u64(0)?;
        w.write_offset(ranges, SectionId::DebugRanges, 4)?;
        w.write_offset(lines, SectionId::DebugLine, 4)?;
        let places = self.addresses.iter().enumerate();
        w.write_placed(&self.entries, places.map(|(i, a)| (a.1, symbol(i, 0))))?;
        // The end of the unit's children.
        w.write_u8(0)?;
        let length = w.len() - start - 4;
        w.write_at(start, &(length as u32).to_le_bytes())
    }

    /// The line program's header after its length: the parameters, the directories, the files.
    fn line_header(&self, cwd: &str) -> Vec<u8> {
        let mut b = Bytes::default();
        // Instructions of 1 byte and one operation, each row a statement.
        b.0.bytes.extend([1, 1, 1]);
        b.0.bytes
            .extend([LINE_BASE as i8 as u8, LINE_RANGE as u8, OPCODE_BASE as u8]);
        b.0.bytes.extend(OPERANDS);
        let mut dirs: Vec<String> = vec![];
        let mut files = Bytes::default();
        for path in &self.paths {
            let (name, dir) = super::file_and_directory(path, cwd);
            let known = dirs.iter().rposition(|d| *d == dir);
            let dir = known.unwrap_or_else(|| {
                dirs.push(dir);
                dirs.len() - 1
            });
            files.string(&name);
            // Its directory, counted from 1; no time and no size.
            files.uleb(dir as u64 + 1);
            files.0.bytes.extend([0, 0]);
        }
        for dir in &dirs {
            // An empty name would end the list.
            b.string(if dir.is_empty() { "." } else { dir });
        }
        b.0.bytes.push(0);
        b.0.bytes.append(&mut files.0.bytes);
        b.0.bytes.push(0);
        b.0.bytes
    }
}

/// Append `part` with its files' `numbers`; where its address goes.
fn put(to: &mut Vec<u8>, part: &Placed, numbers: &[u32]) -> usize {
    let start = to.len();
    to.extend_from_slice(&part.bytes);
    for &(at, file) in &part.files {
        let n = numbers[file as usize];
        let at = start + at as usize;
        for (i, byte) in to[at..at + FILE_BYTES].iter_mut().enumerate() {
            let more = if i + 1 < FILE_BYTES { 0x80 } else { 0 };
            *byte = (n >> (7 * i)) as u8 & 0x7f | more;
        }
    }
    start + part.address as usize
}

fn abbreviation_table() -> Vec<u8> {
    use gimli::{
        DW_AT_comp_dir as COMP_DIR, DW_AT_decl_file as DECL_FILE, DW_AT_decl_line as DECL_LINE,
        DW_AT_high_pc as HIGH_PC, DW_AT_language as LANGUAGE, DW_AT_linkage_name as LINKAGE_NAME,
        DW_AT_low_pc as LOW_PC, DW_AT_name as NAME, DW_AT_producer as PRODUCER,
        DW_AT_ranges as RANGES, DW_AT_stmt_list as STMT_LIST, DW_FORM_addr as ADDR,
        DW_FORM_data2 as DATA2, DW_FORM_sec_offset as SEC_OFFSET, DW_FORM_string as STRING,
        DW_FORM_udata as UDATA,
    };
    let function = [
        (NAME, STRING),
        (LINKAGE_NAME, STRING),
        (LOW_PC, ADDR),
        (HIGH_PC, UDATA),
        (DECL_FILE, UDATA),
        (DECL_LINE, UDATA),
    ];
    let unit = [
        (PRODUCER, STRING),
        (LANGUAGE, DATA2),
        (NAME, STRING),
        (COMP_DIR, STRING),
        (LOW_PC, ADDR),
        (RANGES, SEC_OFFSET),
        (STMT_LIST, SEC_OFFSET),
    ];
    let mut b = Bytes::default();
    let all = [
        (UNIT, gimli::DW_TAG_compile_unit, true, &unit[..]),
        (FUNCTION, gimli::DW_TAG_subprogram, false, &function[..]),
        (
            FUNCTION_NOWHERE,
            gimli::DW_TAG_subprogram,
            false,
            &function[..4],
        ),
    ];
    for (code, tag, children, attributes) in all {
        b.0.bytes.push(code);
        b.uleb(tag.0.into());
        b.0.bytes.push(u8::from(children));
        for (name, form) in attributes {
            b.uleb(name.0.into());
            b.uleb(form.0.into());
        }
        b.0.bytes.extend([0, 0]);
    }
    b.0.bytes.push(0);
    b.0.bytes
}
