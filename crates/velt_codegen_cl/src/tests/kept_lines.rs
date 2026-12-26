//! The debug information of kept functions (`crate::debug_info::kept`), read back: it says what a
//! fresh build's says.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use cranelift_codegen::gimli;
use object::{Object, ObjectSection, ObjectSymbol};
use velt_vir::vir::*;

use super::kept::{emit, try_emit, Store};
use super::objects::TARGETS;
use crate::Extent;

type Slice<'a> = gimli::EndianSlice<'a, gimli::LittleEndian>;

/// A function's name, its address and size, and the file and line it is declared at.
type Function = (String, u64, u64, Option<(String, u64)>);

/// What a debugger reads: the functions by linkage name; the rows; the units' ranges.
#[derive(Debug, Default, PartialEq, Eq)]
struct View {
    /// Per function: its parameters, variables and blocks, their types spelled out ([`Reader`]).
    variables: BTreeMap<String, String>,
    functions: BTreeMap<String, Function>,
    /// Address, file, line, column, whether the body starts here, whether a sequence ends here.
    rows: BTreeSet<(u64, String, u64, u64, bool, bool)>,
    ranges: BTreeSet<(u64, u64)>,
}

/// Entries as text.
struct Reader<'a, 'b> {
    dwarf: &'b gimli::Dwarf<Slice<'a>>,
    unit: &'b gimli::Unit<Slice<'a>>,
}

impl<'a> Reader<'a, '_> {
    /// The children of the entry at `at`, each with its attributes and children.
    fn children(&self, at: gimli::UnitOffset, out: &mut String) {
        let mut tree = self.unit.entries_tree(Some(at)).unwrap();
        self.of_node(tree.root().unwrap(), &mut vec![], out);
    }

    fn of_node(
        &self,
        node: gimli::EntriesTreeNode<Slice<'a>>,
        path: &mut Vec<gimli::UnitOffset>,
        out: &mut String,
    ) {
        let mut children = node.children();
        while let Some(child) = children.next().unwrap() {
            out.push_str(" (");
            self.entry(child.entry(), path, out);
            self.of_node(child, path, out);
            out.push(')');
        }
    }

    fn entry(
        &self,
        e: &gimli::DebuggingInformationEntry<Slice<'a>>,
        path: &mut Vec<gimli::UnitOffset>,
        out: &mut String,
    ) {
        use std::fmt::Write;
        let tag = e.tag().to_string();
        out.push_str(tag.trim_start_matches("DW_TAG_"));
        for a in e.attrs() {
            let name = a.name().to_string();
            write!(out, " {}=", name.trim_start_matches("DW_AT_")).unwrap();
            match a.value() {
                gimli::AttributeValue::UnitRef(ty) => self.ty(ty, path, out),
                gimli::AttributeValue::RangeListsRef(_) => {
                    let mut ranges = self.dwarf.die_ranges(self.unit, e).unwrap();
                    while let Some(r) = ranges.next().unwrap() {
                        write!(out, "{:x}-{:x},", r.begin, r.end).unwrap();
                    }
                }
                gimli::AttributeValue::Exprloc(x) => write!(out, "{:x?}", x.0.slice()).unwrap(),
                gimli::AttributeValue::FileIndex(n) => {
                    let lines = self.unit.line_program.as_ref().unwrap().header();
                    let path = lines.file(n).unwrap().path_name();
                    let path = self.dwarf.attr_string(self.unit, path).unwrap();
                    out.push_str(&path.to_string_lossy());
                }
                value => match self.dwarf.attr_string(self.unit, value) {
                    Ok(s) => write!(out, "{:?}", s.to_string_lossy()).unwrap(),
                    Err(_) => {
                        let n = value.sdata_value().map(|n| n.to_string());
                        out.push_str(&n.unwrap_or_else(|| format!("{value:?}")));
                    }
                },
            }
        }
    }

    /// The type at `at`, spelled out; one it is inside of by how far out it is.
    fn ty(&self, at: gimli::UnitOffset, path: &mut Vec<gimli::UnitOffset>, out: &mut String) {
        if let Some(known) = path.iter().rev().position(|p| *p == at) {
            return out.push_str(&format!("<{known}"));
        }
        path.push(at);
        let mut tree = self.unit.entries_tree(Some(at)).unwrap();
        let node = tree.root().unwrap();
        out.push('{');
        self.entry(node.entry(), path, out);
        self.of_node(node, path, out);
        out.push('}');
        path.pop();
    }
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
            let reader = Reader {
                dwarf: &dwarf,
                unit: &unit,
            };
            let mut children = String::new();
            reader.children(e.offset(), &mut children);
            out.variables.insert(symbol.clone(), children);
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

/// Line of statement `stmt` (the terminator: `stmts.len()`) of block `block` of function `func`.
pub(super) fn line_of(func: usize, block: usize, stmt: usize) -> u32 {
    (1000 * func + 10 * block + stmt + 1) as u32
}

/// `fib` with a source location on every statement and terminator, all in `fib.velt`.
pub(super) fn located_fib() -> Program {
    let mut program = super::programs::fib().program;
    program.files = vec!["/src/fib.velt".into()];
    for (fi, f) in program.funcs.iter_mut().enumerate() {
        f.locs = (f.blocks.iter().enumerate())
            .map(|(bi, b)| {
                (0..=b.stmts.len())
                    .map(|si| {
                        Some(SrcLoc {
                            file: 0,
                            line: line_of(fi, bi, si),
                            col: 1,
                        })
                    })
                    .collect()
            })
            .collect();
    }
    program
}

/// `fib` with a second file, lines and columns far apart, and code without a line; its last
/// function has none at all.
fn program() -> Program {
    let mut program = located_fib();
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

/// `main` with a parameter or variable of each kind of debug type, some in blocks of their own; `pad`
/// types nothing uses come first, so that every number is another one. `at`: where the class's
/// second field is.
pub(super) fn typed(pad: u32, at: u32) -> Program {
    let mut program = located_fib();
    let base = pad;
    let agg = |program: &mut Program, name: &str, size, fields: &[(Ty, u32)]| {
        program.aggs.push(AggLayout {
            name: name.into(),
            size,
            align: 8,
            fields: fields.to_vec(),
        });
        AggId(program.aggs.len() as u32 - 1)
    };
    for _ in 0..pad {
        agg(&mut program, "nothing", 8, &[(Ty::I64, 0)]);
    }
    let point = agg(&mut program, "Point", 16, &[(Ty::F64, 0), (Ty::I32, 8)]);
    let object = agg(
        &mut program,
        "Node",
        at + 8,
        &[(Ty::Ptr, 0), (Ty::Agg(point), 8), (Ty::Ptr, at)],
    );
    let option = agg(&mut program, "option", 16, &[(Ty::Bool, 0), (Ty::F64, 8)]);
    let either = agg(&mut program, "either", 16, &[(Ty::I32, 0)]);
    let view = agg(&mut program, "view", 16, &[(Ty::I32, 0), (Ty::F64, 8)]);
    let cell = agg(&mut program, "cell", 16, &[(Ty::U64, 0), (Ty::F64, 8)]);
    let id = |n: u32| DebugTyId(base + n);
    let field = |name: &str, index, ty| DebugField {
        name: name.into(),
        index,
        ty: id(ty),
    };
    let kinds = [
        ("number", DebugKind::Scalar(Ty::F64)),
        ("string", DebugKind::Str),
        ("Node[]", DebugKind::Array { elem: id(4) }),
        (
            "Point",
            DebugKind::Struct {
                agg: point,
                fields: vec![field("x", 0, 0), field("y", 1, 0)],
            },
        ),
        (
            "Node",
            DebugKind::Class {
                obj: object,
                fields: vec![field("at", 1, 3), field("next", 2, 5)],
            },
        ),
        (
            "Node | null",
            DebugKind::Option {
                inner: id(4),
                repr: Ty::Ptr,
            },
        ),
        (
            "number | null",
            DebugKind::Option {
                inner: id(0),
                repr: Ty::Agg(option),
            },
        ),
        (
            "Color",
            DebugKind::Enum {
                members: vec![("Red".into(), 0), ("Green".into(), -5)],
            },
        ),
        (
            "Either",
            DebugKind::Tagged {
                agg: either,
                variants: vec![
                    DebugVariant {
                        name: "None".into(),
                        view: either,
                        fields: vec![],
                    },
                    DebugVariant {
                        name: "Some".into(),
                        view,
                        fields: vec![field("value", 1, 0)],
                    },
                ],
            },
        ),
        (
            "shared<number>",
            DebugKind::Shared {
                boxed: cell,
                inner: id(0),
            },
        ),
        ("() => void", DebugKind::Opaque(Ty::Agg(cell))),
        ("Map", DebugKind::Opaque(Ty::Ptr)),
        (
            "nothing | null",
            DebugKind::Option {
                inner: id(0),
                repr: Ty::Bool,
            },
        ),
        ("void", DebugKind::Opaque(Ty::Unit)),
    ];
    for i in 0..pad {
        program.debug_types.push(DebugTy {
            key: (1 << 64) + u128::from(i),
            name: format!("nothing{i}"),
            kind: DebugKind::Scalar(Ty::I32),
        });
    }
    let n = kinds.len() as u32;
    program
        .debug_types
        .extend(kinds.map(|(name, kind)| DebugTy {
            key: velt_vir::fingerprint::fingerprint(name),
            name: name.into(),
            kind,
        }));
    for f in &mut program.funcs {
        let (first, last) = (
            f.first_loc().unwrap(),
            f.locs.iter().flatten().flatten().max(),
        );
        let (first, last) = (first, *last.unwrap());
        let params = f.params.len();
        for i in 0..n {
            // One in two is held as a pointer to it, some end with a block before the function's.
            let mut l = LocalDecl::new(Ty::I64, Some(format!("v{i}")));
            l.debug = Some(Box::new(LocalDebug {
                decl: SrcLoc {
                    line: first.line + i,
                    ..first
                },
                end: (i % 3 == 1).then_some(SrcLoc {
                    line: last.line - i.min(last.line - first.line),
                    ..last
                }),
                ty: id(i),
                by_ref: i % 2 == 1,
                param: false,
            }));
            f.locals.push(l);
        }
        for l in &mut f.locals[..params] {
            l.name = Some("p".into());
            l.debug = Some(Box::new(LocalDebug {
                decl: first,
                end: None,
                ty: id(0),
                by_ref: false,
                param: true,
            }));
        }
    }
    program
}

/// A kept function's variables, their blocks and types are a fresh build's: in the same program, in
/// one that numbers everything otherwise, and beside compiled functions, with which it shares
/// them. A type laid out anew is described as it is now, and one the program doesn't describe is
/// an error.
#[test]
fn kept_variables_are_described_as_in_a_fresh_build() {
    for (target, ..) in TARGETS {
        let program = typed(0, 24);
        let first = Store::of(&program, BTreeMap::new());
        let fresh = emit(&program, target, false, &first);
        let want = view(&fresh);
        let main = &want.variables["velt_main"];
        for part in [
            "$tagged",
            "$option",
            "enumerator",
            "Node object",
            "lexical_block",
        ] {
            assert!(main.contains(part), "{target}: no {part} in {main}");
        }
        assert!(main.contains("<"), "{target}: a type of itself: {main}");
        let kept = first.made();
        for compiled in [None, Some("velt_main")] {
            let other = typed(3, 24);
            let mut kept = kept.clone();
            if let Some(name) = compiled {
                kept.remove(name);
            }
            let store = Store::of(&other, kept);
            let again = emit(&other, target, false, &store);
            assert_eq!(want, view(&again), "{target}, compiled: {compiled:?}");
            let size = |object: &[u8]| {
                let file = object::File::parse(object).unwrap();
                section(&file, gimli::SectionId::DebugInfo).len()
            };
            assert_eq!(
                size(&fresh),
                size(&again),
                "{target}: each type is there once"
            );
        }
        let moved = typed(0, 32);
        let fresh = view(&emit(
            &moved,
            target,
            false,
            &Store::of(&moved, BTreeMap::new()),
        ));
        let again = view(&emit(
            &moved,
            target,
            false,
            &Store::of(&moved, kept.clone()),
        ));
        assert_eq!(fresh.variables, again.variables, "{target}");
        assert_ne!(want.variables, again.variables, "{target}");

        let mut other = typed(0, 24);
        other.debug_types.clear();
        let e = try_emit(&other, target, &Store::of(&other, kept)).unwrap_err();
        assert!(e.contains("doesn't describe a kept variable's type"), "{e}");
    }
}

/// `typed` with every line of its file `by` further down, two functions that name a place (one in
/// that file, one in another, where nothing moves), and rows in the other file.
fn moved(by: u32) -> Program {
    placed(by, 90)
}

/// [`moved`], where `here` starts at line 90 and names line `line`.
fn placed(by: u32, line: u32) -> Program {
    let mut program = typed(0, 24);
    program.files.push("lib/other.velt".into());
    let place = |file, line| SrcLoc { file, line, col: 9 };
    for (name, file, at) in [("here", 0, line + by), ("there", 1, 95)] {
        let at = place(file, at);
        let shown = &program.files[file as usize];
        let text = format!("no way at {shown}:{}:{}", at.line, at.col);
        program.statics.push(StaticData {
            bytes: text.clone().into(),
            align: 1,
            address_free: true,
            ..StaticData::default()
        });
        let bytes = StaticId(program.statics.len() as u32 - 1);
        program.statics.push(StaticData {
            bytes: position_words(&text).to_vec(),
            align: 8,
            relocs: vec![(0, Const::Static(bytes))],
            address_free: true,
            position: true,
            place: Some(at),
            ..StaticData::default()
        });
        let object = StaticId(program.statics.len() as u32 - 1);
        let mut fb = super::FuncBuilder::internal(name, &[], Ty::Ptr);
        let b = fb.block();
        let object = Operand::Const(Const::Static(object), Ty::Ptr);
        fb.term(b, Terminator::Return(object));
        let mut f = fb.finish();
        f.locs = vec![vec![Some(place(0, 90))]];
        program.funcs.push(f);
    }
    for f in &mut program.funcs {
        for (i, loc) in f.locs.iter_mut().flatten().flatten().enumerate() {
            match i % 4 == 2 {
                true => loc.file = 1,
                false => loc.line += by,
            }
        }
        let described = f.locals.iter_mut().filter_map(|l| l.debug.as_mut());
        for (i, d) in described.enumerate() {
            if i == 6 {
                d.decl.file = 1;
                continue;
            }
            d.decl.line += by;
            d.end.iter_mut().for_each(|e| e.line += by);
        }
    }
    program
}

/// Functions kept from a build whose file had fewer or more lines above them make, byte for byte,
/// the object of a build from nothing: line tables, declarations, and the texts of places.
#[test]
fn lines_added_above_make_nothing_anew() {
    for (target, ..) in TARGETS {
        let before = moved(10);
        let first = Store::of(&before, BTreeMap::new());
        let old = emit(&before, target, false, &first);
        let kept = first.made();
        // A build from nothing has them where they are: `by` further down, in that file alone.
        let (here, there) = (view(&old).rows, moved(1010));
        let there = view(&emit(
            &there,
            target,
            false,
            &Store::of(&there, BTreeMap::new()),
        ));
        assert!(here.iter().any(|r| r.1.ends_with("fib.velt")) && here.iter().any(|r| r.2 == 0));
        assert!(here.iter().any(|r| r.1.ends_with("other.velt")));
        let down = here.into_iter().map(|mut r| {
            r.2 += if r.1.ends_with("fib.velt") { 1000 } else { 0 };
            r
        });
        assert_eq!(down.collect::<BTreeSet<_>>(), there.rows, "{target}");
        for by in [0, 11, 1000, 200_000] {
            let now = moved(by);
            let fresh = emit(&now, target, false, &Store::of(&now, BTreeMap::new()));
            assert!(old != fresh, "{target}");
            let again = emit(&now, target, false, &Store::of(&now, kept.clone()));
            assert_eq!(view(&fresh), view(&again), "{target}, {by} lines");
            assert!(fresh == again, "{target}, {by} lines");
        }
        let mut lost = Store::of(&before, kept);
        lost.extents.clear();
        let e = try_emit(&before, target, &lost).unwrap_err();
        assert!(e.contains("is from another line"), "{e}");
    }
}

/// What isn't the definition's own doesn't move with it: a place above it in the same file (a
/// constructor names those of its class's fields), and a callee named after the place of its call.
/// Such a function is right only at the line it was made at, and is refused elsewhere, as is one
/// whose definition isn't known.
#[test]
fn lines_of_another_definition_hold_a_function_in_place() {
    let target = "x86_64-unknown-linux-gnu";
    let kept = |program: &Program| {
        let first = Store::of(program, BTreeMap::new());
        emit(program, target, false, &first);
        first.made()
    };
    let before = moved(10);
    let free = kept(&before);
    assert!(free.values().all(|code| code.moves));

    let above = placed(10, 89);
    let mut called = before.clone();
    let fib = called.funcs.iter().position(|f| f.symbol == "fib").unwrap();
    called.funcs[fib].symbol = "_V3fib_L2f_13_4".into();
    for (program, held) in [(above, "here"), (called, "velt_main")] {
        let code = kept(&program);
        let still: Vec<_> = code
            .iter()
            .filter(|(_, c)| !c.moves)
            .map(|(n, _)| n)
            .collect();
        assert!(still.iter().any(|n| *n == held), "{held}: {still:?}");
        assert!(still.len() < code.len(), "{still:?}");
        // In place it is as good as any.
        let store = Store::of(&program, code.clone());
        let fresh = emit(
            &program,
            target,
            false,
            &Store::of(&program, BTreeMap::new()),
        );
        assert!(fresh == emit(&program, target, false, &store));
        let code = &code[held];
        let at = |line| {
            let start = SrcLoc {
                file: 0,
                line,
                col: 1,
            };
            Some(Extent { start, last: line })
        };
        assert!(code.is_in_place(at(code.line)) && !code.is_in_place(at(code.line + 1)));
        assert!(code.is_in_place(None) && !free[held].is_in_place(None));
        let mut lower = Store::of(&program, BTreeMap::from([(held.to_string(), code.clone())]));
        lower.extents = vec![at(code.line + 1); program.funcs.len()];
        let e = try_emit(&program, target, &lower).unwrap_err();
        assert!(e.contains("is from another line"), "{e}");
    }
}
