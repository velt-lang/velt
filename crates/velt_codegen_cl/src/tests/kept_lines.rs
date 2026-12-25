//! The debug information of kept functions (`crate::debug_info::kept`), read back: it says what a
//! fresh build's says.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use cranelift_codegen::gimli;
use object::{Object, ObjectSection, ObjectSymbol};
use velt_vir::vir::*;

use super::kept::{emit, Store};
use super::objects::TARGETS;

type Slice<'a> = gimli::EndianSlice<'a, gimli::LittleEndian>;

/// A function's name, its address and size, and the file and line it is declared at.
type Function = (String, u64, u64, Option<(String, u64)>);

/// What a debugger reads: the functions by linkage name; the rows; the units' ranges.
#[derive(Debug, Default, PartialEq, Eq)]
struct View {
    functions: BTreeMap<String, Function>,
    /// Address, file, line, column, whether the body starts here, whether a sequence ends here.
    rows: BTreeSet<(u64, String, u64, u64, bool, bool)>,
    ranges: BTreeSet<(u64, u64)>,
}

/// Section `id` of `file` with the functions' addresses written in, as they are in the object.
fn section<'a>(file: &object::File<'a>, id: gimli::SectionId) -> Cow<'a, [u8]> {
    let names = [id.name().to_string(), format!("__{}", &id.name()[1..])];
    let named = |n: &str| names.iter().any(|m| m == n);
    let Some(section) = file.sections().find(|s| s.name().is_ok_and(named)) else {
        return Cow::Borrowed(&[]);
    };
    let mut data = section.data().unwrap().to_vec();
    if file.format() != object::BinaryFormat::MachO {
        for (at, r) in section.relocations() {
            let object::RelocationTarget::Symbol(s) = r.target() else {
                continue;
            };
            let s = file.symbol_by_index(s).unwrap();
            if s.kind() != object::SymbolKind::Text {
                continue;
            }
            let slot = &mut data[at as usize..at as usize + 8];
            let there = match r.has_implicit_addend() {
                true => i64::from_le_bytes(slot.try_into().unwrap()),
                false => 0,
            };
            let address = s.address() as i64 + there + r.addend();
            slot.copy_from_slice(&address.to_le_bytes());
        }
    }
    Cow::Owned(data)
}

fn view(object: &[u8]) -> View {
    let file = object::File::parse(object).unwrap();
    let load = |id| Ok::<_, gimli::Error>(section(&file, id));
    let sections = gimli::DwarfSections::load(load).unwrap();
    let dwarf = sections.borrow(|s| gimli::EndianSlice::new(s, gimli::LittleEndian));
    let mut out = View::default();
    let mut units = dwarf.units();
    while let Some(header) = units.next().unwrap() {
        let unit = dwarf.unit(header).unwrap();
        let mut ranges = dwarf.unit_ranges(&unit).unwrap();
        while let Some(r) = ranges.next().unwrap() {
            assert!(out.ranges.insert((r.begin, r.end)));
        }
        let text = |v: gimli::AttributeValue<Slice>| {
            let s = dwarf.attr_string(&unit, v).unwrap();
            s.to_string_lossy().into_owned()
        };
        let lines = unit.line_program.clone().unwrap();
        let path = |n: u64| {
            let header = lines.header();
            let file = header.file(n).unwrap_or_else(|| panic!("no file {n}"));
            let dir = text(file.directory(header).expect("directory"));
            format!("{dir}/{}", text(file.path_name()))
        };
        let mut entries = unit.entries();
        while let Some(e) = entries.next_dfs().unwrap() {
            if e.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            let get = |at| e.attr_value(at);
            let Some(gimli::AttributeValue::Addr(low)) = get(gimli::DW_AT_low_pc) else {
                panic!("a function without an address");
            };
            let high = get(gimli::DW_AT_high_pc).unwrap().udata_value().unwrap();
            let decl = get(gimli::DW_AT_decl_file).map(|f| match f {
                gimli::AttributeValue::FileIndex(f) => path(f),
                other => panic!("decl_file {other:?}"),
            });
            let line = get(gimli::DW_AT_decl_line).map(|l| l.udata_value().unwrap());
            let name = text(get(gimli::DW_AT_name).unwrap());
            let symbol = text(get(gimli::DW_AT_linkage_name).unwrap());
            let function = (name, low, high, decl.zip(line));
            assert!(out.functions.insert(symbol, function).is_none());
        }
        let mut rows = lines.clone().rows();
        while let Some((_, row)) = rows.next_row().unwrap() {
            let column = match row.column() {
                gimli::ColumnType::LeftEdge => 0,
                gimli::ColumnType::Column(c) => c.get(),
            };
            let line = row.line().map_or(0, |l| l.get());
            // Code without a line has no file either, whichever the program was at.
            let file = match line {
                0 => String::new(),
                _ => path(row.file_index()),
            };
            let end = row.end_sequence();
            let (file, line, column) = match end {
                true => (String::new(), 0, 0),
                false => (file, line, column),
            };
            out.rows
                .insert((row.address(), file, line, column, row.prologue_end(), end));
        }
    }
    out
}

/// `fib` with a second file, lines and columns far apart, and code without a line; its last
/// function has none at all.
fn program() -> Program {
    let mut program = super::debug_info::located_fib();
    program.files.push("lib/other.velt".into());
    let last = program.funcs.len() - 1;
    for (i, f) in program.funcs.iter_mut().enumerate() {
        for (j, loc) in f.locs.iter_mut().flatten().enumerate() {
            *loc = match (i + j) % 5 {
                _ if i == last => None,
                0 => None,
                1 => loc.map(|l| SrcLoc { file: 1, ..l }),
                2 => loc.map(|l| SrcLoc {
                    line: 100_000 - l.line,
                    col: 300,
                    ..l
                }),
                _ => *loc,
            };
        }
    }
    program
}

/// On every target, when all functions are kept and when one is compiled beside them.
#[test]
fn kept_lines_say_what_a_fresh_build_says() {
    let program = program();
    for (target, ..) in TARGETS {
        let first = Store::of(&program, BTreeMap::new());
        let want = view(&emit(&program, target, false, &first));
        let files: BTreeSet<_> = want.rows.iter().map(|r| &r.1).collect();
        assert!(
            files.len() == 3 && want.rows.len() > 20,
            "{target}: {want:?}"
        );
        assert_eq!(want.functions.len(), program.funcs.len(), "{target}");
        let mut kept = first.made();
        for fresh in [None, Some("velt_main")] {
            if let Some(name) = fresh {
                kept.remove(name).expect(name);
            }
            let store = Store::of(&program, kept.clone());
            let got = view(&emit(&program, target, false, &store));
            assert_eq!(want, got, "{target}, compiled: {fresh:?}");
        }
    }
}
