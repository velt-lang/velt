//! DWARF line tables: in objects (ELF, Mach-O, COFF) and in the in-memory images of
//! JIT code registered through the GDB JIT interface.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use cranelift_codegen::gimli;
use cranelift_jit::{JITBuilder, JITModule};
use object::{BinaryFormat, Object, ObjectSection, ObjectSymbol};

use super::objects::TARGETS;
use super::programs;
use super::*;
use crate::debug_info::jit;
use crate::{emit_object, CodegenOptions};
use velt_vir::vir;

/// Line of statement `stmt` (the terminator: `stmts.len()`) of block `block` of function `func`.
fn line_of(func: usize, block: usize, stmt: usize) -> u32 {
    (1000 * func + 10 * block + stmt + 1) as u32
}

/// `fib` with a source location on every statement and terminator, all in `fib.velt`.
pub(super) fn located_fib() -> Program {
    let mut program = programs::fib().program;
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

/// Every line of `located_fib` that has a statement.
fn all_lines(program: &Program) -> BTreeSet<u64> {
    let mut lines = BTreeSet::new();
    for (fi, f) in program.funcs.iter().enumerate() {
        for (bi, b) in f.blocks.iter().enumerate() {
            for si in 0..=b.stmts.len() {
                lines.insert(u64::from(line_of(fi, bi, si)));
            }
        }
    }
    lines
}

/// The DWARF of an object or image, read back: (subprogram linkage names with their
/// `DW_AT_low_pc` as written, line rows as (address, file name, line)).
type Lines = (BTreeMap<String, u64>, Vec<(u64, String, u64)>);

fn read_dwarf(file: &object::File) -> Lines {
    let load = |id: gimli::SectionId| -> Result<Cow<'_, [u8]>, gimli::Error> {
        let names = [id.name().to_string(), format!("__{}", &id.name()[1..])];
        let data = (file.sections())
            .find(|s| s.name().is_ok_and(|n| names.iter().any(|m| m == n)))
            .and_then(|s| s.data().ok())
            .unwrap_or(&[]);
        Ok(Cow::Borrowed(data))
    };
    let sections = gimli::DwarfSections::load(load).unwrap();
    let dwarf = sections.borrow(|s| gimli::EndianSlice::new(s, gimli::LittleEndian));
    let (mut names, mut rows) = (BTreeMap::new(), vec![]);
    let mut units = dwarf.units();
    while let Some(header) = units.next().unwrap() {
        let unit = dwarf.unit(header).unwrap();
        let mut entries = unit.entries();
        while let Some(entry) = entries.next_dfs().unwrap() {
            if entry.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            let value = entry
                .attr_value(gimli::DW_AT_linkage_name)
                .expect("linkage name");
            let name = dwarf.attr_string(&unit, value).unwrap();
            let low_pc = match entry.attr_value(gimli::DW_AT_low_pc) {
                Some(gimli::AttributeValue::Addr(a)) => a,
                other => panic!("low_pc {other:?}"),
            };
            names.insert(name.to_string_lossy().into_owned(), low_pc);
        }
        let program = unit.line_program.clone().unwrap();
        let mut program_rows = program.rows();
        while let Some((header, row)) = program_rows.next_row().unwrap() {
            if row.end_sequence() {
                continue;
            }
            let file = row.file(header).unwrap();
            let name = dwarf.attr_string(&unit, file.path_name()).unwrap();
            let line = row.line().map_or(0, |l| l.get());
            rows.push((row.address(), name.to_string_lossy().into_owned(), line));
        }
    }
    (names, rows)
}

#[test]
fn objects_carry_line_tables() {
    let program = located_fib();
    for (triple, fmt, _) in TARGETS {
        let opts = CodegenOptions {
            target: triple.into(),
            optimize: false,
            cpu: None,
        };
        let bytes = emit_object(&program, &opts).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let line_section = file
            .sections()
            .find(|s| s.name().is_ok_and(|n| n.ends_with("debug_line")));
        let line_section = line_section.unwrap_or_else(|| panic!("{triple}: no debug_line"));
        if fmt == BinaryFormat::Coff {
            // The long name through the string table; offsets into other debug sections are
            // section-relative (an address would be wrong once lld-link places the section).
            assert_eq!(line_section.name().unwrap(), ".debug_line", "{triple}");
            let info = file.section_by_name(".debug_info").expect("debug_info");
            let kinds: Vec<object::RelocationKind> =
                info.relocations().map(|(_, r)| r.kind()).collect();
            assert!(
                kinds.contains(&object::RelocationKind::SectionOffset),
                "{triple}: {kinds:?}"
            );
            assert!(info.relocations().all(|(_, r)| match r.target() {
                object::RelocationTarget::Symbol(i) => {
                    let s = file.symbol_by_index(i).unwrap();
                    s.kind() == object::SymbolKind::Text
                        || r.kind() == object::RelocationKind::SectionOffset
                }
                _ => r.kind() == object::RelocationKind::SectionOffset,
            }));
        }
        if fmt == BinaryFormat::MachO {
            assert_eq!(line_section.name().unwrap(), "__debug_line", "{triple}");
            assert_eq!(
                line_section.segment_name().unwrap(),
                Some("__DWARF"),
                "{triple}"
            );
        }
        let (names, rows) = read_dwarf(&file);
        if fmt == BinaryFormat::MachO {
            // Debuggers read Mach-O DWARF in the object without applying relocations: each
            // function's address is in place, as in the object (section address + offset).
            // Regression: they were all 0, so LLDB put every line in the first function.
            for f in &program.funcs {
                let sym = file
                    .symbol_by_name(&super::objects::obj_name(fmt, &f.symbol))
                    .unwrap();
                assert_eq!(names[&f.symbol], sym.address(), "{triple}: {}", f.symbol);
            }
            let starts: BTreeSet<u64> = names.values().copied().collect();
            assert_eq!(starts.len(), names.len(), "{triple}: {names:?}");
            // The relocations, for dsymutil, are against the code section.
            assert!(line_section
                .relocations()
                .all(|(_, r)| matches!(r.target(), object::RelocationTarget::Section(_))));
        } else {
            // One address relocation per sequence start, against the function symbols.
            let symbols: BTreeSet<String> = line_section
                .relocations()
                .filter_map(|(_, r)| match r.target() {
                    object::RelocationTarget::Symbol(i) => {
                        let s = file.symbol_by_index(i).ok()?;
                        (s.kind() == object::SymbolKind::Text)
                            .then(|| s.name().unwrap().to_string())
                    }
                    _ => None,
                })
                .collect();
            let want: BTreeSet<String> = (program.funcs.iter())
                .map(|f| super::objects::obj_name(fmt, &f.symbol))
                .collect();
            assert_eq!(symbols, want, "{triple}");
        }
        let symbols: BTreeSet<String> = program.funcs.iter().map(|f| f.symbol.clone()).collect();
        assert_eq!(
            names.keys().cloned().collect::<BTreeSet<_>>(),
            symbols,
            "{triple}"
        );
        let lines: BTreeSet<u64> = rows.iter().map(|r| r.2).filter(|&l| l > 0).collect();
        assert!(lines.is_subset(&all_lines(&program)), "{triple}: {lines:?}");
        assert!(rows.iter().all(|r| r.1 == "fib.velt"), "{triple}: {rows:?}");
        // Most statements produce code with their own row (some are folded into others).
        assert!(
            lines.len() * 2 > all_lines(&program).len(),
            "{triple}: {lines:?}"
        );
    }
}

/// `located_fib` with `fib`'s param `n` and its local `s` (the sum) described as `number`
/// variables.
fn fib_with_variables() -> Program {
    let mut program = located_fib();
    program.debug_types = vec![vir::DebugTy {
        key: 0,
        name: "number".into(),
        kind: vir::DebugKind::Scalar(Ty::I64),
    }];
    let fib = program
        .funcs
        .iter_mut()
        .find(|f| f.symbol == "fib")
        .unwrap();
    for (local, name, line) in [(0, "n", 1), (6, "s", 5)] {
        let l = &mut fib.locals[local];
        l.name = Some(name.into());
        l.debug = Some(Box::new(vir::LocalDebug {
            decl: SrcLoc {
                file: 0,
                line,
                col: 1,
            },
            end: None,
            ty: vir::DebugTyId(0),
            by_ref: false,
            param: local == 0,
        }));
    }
    program
}

/// A variable read back: (tag, name, type name, location expression, lexical blocks around it).
type Var = (gimli::DwTag, String, String, Vec<u8>, usize);

/// The variables under the subprogram `symbol`.
fn read_variables(file: &object::File, symbol: &str) -> Vec<Var> {
    let load = |id: gimli::SectionId| -> Result<Cow<'_, [u8]>, gimli::Error> {
        let names = [id.name().to_string(), format!("__{}", &id.name()[1..])];
        let data = (file.sections())
            .find(|s| s.name().is_ok_and(|n| names.iter().any(|m| m == n)))
            .and_then(|s| s.data().ok())
            .unwrap_or(&[]);
        Ok(Cow::Borrowed(data))
    };
    let sections = gimli::DwarfSections::load(load).unwrap();
    let dwarf = sections.borrow(|s| gimli::EndianSlice::new(s, gimli::LittleEndian));
    let mut units = dwarf.units();
    let header = units.next().unwrap().expect("a unit");
    let unit = dwarf.unit(header).unwrap();
    let string = |e: &gimli::DebuggingInformationEntry<_>, at| {
        let v = e.attr_value(at)?;
        Some(
            dwarf
                .attr_string(&unit, v)
                .ok()?
                .to_string_lossy()
                .into_owned(),
        )
    };
    let mut out = vec![];
    // Depth-first: the variables below the subprogram, directly or in lexical blocks.
    let mut inside = None;
    let mut entries = unit.entries();
    while let Some(e) = entries.next_dfs().unwrap() {
        let depth = e.depth();
        if inside.is_some_and(|d| depth <= d) {
            inside = None;
        }
        if e.tag() == gimli::DW_TAG_subprogram {
            if string(e, gimli::DW_AT_linkage_name).as_deref() == Some(symbol) {
                inside = Some(depth);
            }
            continue;
        }
        let Some(sub_depth) = inside else { continue };
        if !matches!(
            e.tag(),
            gimli::DW_TAG_variable | gimli::DW_TAG_formal_parameter
        ) {
            continue;
        }
        let ty = match e.attr_value(gimli::DW_AT_type) {
            Some(gimli::AttributeValue::UnitRef(o)) => {
                let t = unit.entry(o).unwrap();
                string(&t, gimli::DW_AT_name).unwrap_or_default()
            }
            other => panic!("type {other:?}"),
        };
        let location = match e.attr_value(gimli::DW_AT_location) {
            Some(gimli::AttributeValue::Exprloc(x)) => x.0.slice().to_vec(),
            other => panic!("location {other:?}"),
        };
        let name = string(e, gimli::DW_AT_name).unwrap_or_default();
        let blocks = (depth - sub_depth - 1) as usize;
        out.push((e.tag(), name, ty, location, blocks));
    }
    out
}

#[test]
fn objects_describe_variables() {
    let program = fib_with_variables();
    for (triple, _, _) in TARGETS {
        let opts = CodegenOptions {
            target: triple.into(),
            optimize: false,
            cpu: None,
        };
        let bytes = emit_object(&program, &opts).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let vars = read_variables(&file, "fib");
        let summary: Vec<(gimli::DwTag, &str, &str, usize)> = vars
            .iter()
            .map(|(t, n, ty, _, blocks)| (*t, n.as_str(), ty.as_str(), *blocks))
            .collect();
        // `s` is in scope from its declaration (line 5) on, after the code of the first lines:
        // a lexical block.
        assert_eq!(
            summary,
            [
                (gimli::DW_TAG_formal_parameter, "n", "number", 0),
                (gimli::DW_TAG_variable, "s", "number", 1),
            ],
            "{triple}"
        );
        // Each in its own frame slot, below the frame pointer.
        let offsets: Vec<i64> = vars
            .iter()
            .map(|(_, _, _, loc, _)| {
                assert_eq!(loc[0], gimli::DW_OP_fbreg.0, "{triple}: {loc:?}");
                let mut r = gimli::EndianSlice::new(&loc[1..], gimli::LittleEndian);
                gimli::leb128::read::signed(&mut r).unwrap()
            })
            .collect();
        assert_ne!(offsets[0], offsets[1], "{triple}");
    }
}

/// A build that is done with its program lets the backend free each function's code once it is
/// compiled, before the object and its debug information are written: the object is the same, line
/// tables and variables included, and the program keeps only its functions' declarations.
#[test]
fn freeing_the_code_after_compiling_writes_the_same_object() {
    for program in [fib_with_variables(), located_fib()] {
        for (triple, _, _) in TARGETS {
            let opts = CodegenOptions {
                target: triple.into(),
                optimize: false,
                cpu: None,
            };
            let kept = emit_object(&program, &opts).unwrap();
            let mut freed = program.clone();
            let (bytes, _) =
                crate::emit_object_freeing(&mut freed, &opts, None, &mut Vec::new()).unwrap();
            assert!(bytes == kept, "{triple}: the objects differ");
            assert!(freed
                .funcs
                .iter()
                .all(|f| f.blocks.is_empty() && f.locs.is_empty()));
            assert_eq!(freed.funcs.len(), program.funcs.len());
            // The callers' translation reads the parameters' declarations (`out_call`).
            let params = |p: &Program| {
                let of = |f: &vir::Function| format!("{:?}", &f.locals[..f.params.len()]);
                p.funcs.iter().map(of).collect::<Vec<_>>()
            };
            assert_eq!(params(&freed), params(&program));
        }
    }
}

/// A compiled function of `n` variables declared one per line from line 10 on, each in scope to
/// the function's end, with `rows` as its line rows: (code offset, line, 0 for none).
fn declarations(n: u32, rows: &[(u32, u32)], size: u32) -> crate::debug_info::FunctionLines {
    let loc = |line| SrcLoc {
        file: 0,
        line,
        col: 1,
    };
    crate::debug_info::FunctionLines {
        symbol: "_V4main".into(),
        name: "main".into(),
        external: false,
        size,
        decl: Some(loc(1)),
        rows: (rows.iter())
            .map(|&(offset, line)| (offset, (line > 0).then(|| loc(line))))
            .collect(),
        body: 4,
        vars: (0..n)
            .map(|k| crate::debug_info::Variable {
                name: format!("v{k}"),
                debug: vir::LocalDebug {
                    decl: loc(10 + k),
                    end: None,
                    ty: vir::DebugTyId(0),
                    by_ref: false,
                    param: false,
                },
                ty: Ty::I64,
                fp_offset: -8 * (i64::from(k) + 1),
            })
            .collect(),
    }
}

/// The size of `.debug_ranges` (DWARF 4: 16 bytes per range and per list end) of the unit
/// describing `function`.
fn ranges_size(function: crate::debug_info::FunctionLines) -> usize {
    use crate::debug_info::{finished, unit, Types};
    use gimli::write::{Address, EndianVec, Sections};
    let program = fib_with_variables();
    let types = Types::new(&program);
    let frame = Some(gimli::X86_64::RBP);
    let start = function.decl.unwrap();
    let lines = finished(&function, &program.files, start, &types, frame);
    let mut unit = unit::Unit::of(&program);
    let described = unit::Described {
        id: cranelift_module::FuncId::from_u32(0),
        size: function.size,
        func: FuncId(0),
        line: start.line,
    };
    unit.place(described, &lines, &types).unwrap();
    let mut sections = Sections::new(EndianVec::new(gimli::LittleEndian));
    unit.write(&mut sections, &|_| Address::Constant(0x1000))
        .unwrap();
    sections.debug_ranges.slice().len()
}

/// Declarations in a row, as the compiler lays them out: per line, located code, a few bytes
/// without a location, located code. Each variable's scope is one range, from its line to the
/// function's last line, so the ranges grow with the function (regression: the bytes without a
/// location cut every scope around them, n² ranges in all, and a debug build of a `main` of
/// 16000 declarations ran out of memory).
#[test]
fn scopes_of_declarations_in_a_row_are_one_range_each() {
    for n in [10u32, 1000] {
        let mut rows = vec![(0, 1)];
        for k in 0..n {
            rows.extend([
                (4 + 20 * k, 10 + k),
                (12 + 20 * k, 0),
                (15 + 20 * k, 10 + k),
            ]);
        }
        // The epilogue, on the function's line.
        rows.push((4 + 20 * n, 1));
        let size = ranges_size(declarations(n, &rows, 8 + 20 * n));
        // The unit's list (the function) and a list of one range per variable.
        assert_eq!(size, 32 * (n as usize + 1), "{n} declarations");
    }
}

/// Code laid out far from source order (here every line's code is followed by code of the
/// function's first line) cuts each scope into as many ranges as lines follow it. Small
/// functions describe them all; a large one stays within ranges in proportion to its code,
/// and the variables that no longer fit are shown in the scope around them.
#[test]
fn scope_ranges_stay_in_proportion_to_the_code() {
    let size_of = |n: u32| {
        let mut rows = vec![(0, 1)];
        for k in 0..n {
            rows.extend([(4 + 20 * k, 10 + k), (14 + 20 * k, 1)]);
        }
        ranges_size(declarations(n, &rows, 4 + 20 * n))
    };
    // Variable k: the code of lines k.. (n - k ranges) and the list's end.
    let all = |n: usize| 32 + 16 * (n * (n + 1) / 2 + n);
    assert_eq!(size_of(8), all(8));
    let (small, large) = (size_of(1000), size_of(2000));
    assert!(small < all(1000) / 10, "{small}");
    assert!(large < small * 5 / 2, "{small} bytes, then {large}");
}

#[test]
fn no_debug_info_without_locations() {
    let program = programs::fib().program;
    let opts = CodegenOptions {
        target: "x86_64-unknown-linux-gnu".into(),
        optimize: false,
        cpu: None,
    };
    let bytes = emit_object(&program, &opts).unwrap();
    let file = object::File::parse(&*bytes).unwrap();
    assert!(!file
        .sections()
        .any(|s| s.name().is_ok_and(|n| n.starts_with(".debug"))));
}

/// The image registered for JIT code: absolute addresses inside the code of each function, a
/// symbol per function, and an allocated `.text` section spanning the code.
#[test]
fn jit_image_describes_the_code() {
    let program = located_fib();
    let isa = crate::isa::make_isa(&crate::host_triple(), None, false, true).unwrap();
    let mut jb = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
    for (name, p) in super::jit::stub_symbols() {
        jb.symbol(name, p);
    }
    let mut module = JITModule::new(jb);
    let built = crate::module::build_module(
        &mut module,
        &*isa,
        &program,
        &crate::module::Naming::Program,
    )
    .unwrap();
    module.finalize_definitions().unwrap();
    assert_eq!(built.unit.functions.len(), program.funcs.len());
    let addresses: Vec<u64> = (built.unit.functions.iter())
        .map(|f| module.get_finalized_function(f.id) as u64)
        .collect();
    let image = jit::elf_image(&program, &built.unit, &addresses).unwrap();
    let file = object::File::parse(&*image).unwrap();

    let start = *addresses.iter().min().unwrap();
    let text = file.section_by_name(".text").expect(".text");
    assert_eq!(text.address(), start);
    for (f, &address) in built.unit.functions.iter().zip(&addresses) {
        let symbol = file
            .symbol_by_name(&program.func(f.func).symbol)
            .expect("symbol");
        assert_eq!(
            (symbol.address(), symbol.size()),
            (address, u64::from(f.size))
        );
        assert!(address + u64::from(f.size) <= text.address() + text.size());
    }
    let (names, rows) = read_dwarf(&file);
    assert_eq!(names.len(), program.funcs.len());
    for (address, _, _) in &rows {
        let inside = (built.unit.functions.iter().zip(&addresses))
            .any(|(f, &a)| (a..a + u64::from(f.size)).contains(address));
        assert!(inside, "row at {address:#x} outside the code");
    }
    let lines: BTreeSet<u64> = rows.iter().map(|r| r.2).filter(|&l| l > 0).collect();
    assert!(lines.is_subset(&all_lines(&program)));
    unsafe { module.free_memory() };
}

/// Whether a registered image describes the code at `address`.
fn is_described(address: u64) -> bool {
    jit::registered_images_for_tests().iter().any(|image| {
        let file = object::File::parse(&**image).unwrap();
        let text = file.section_by_name(".text").expect(".text");
        (text.address()..text.address() + text.size()).contains(&address)
    })
}

/// Registration links images into the descriptor list, newest first, and is timed.
#[test]
fn jit_images_are_registered() {
    let program = located_fib();
    let session_symbols = super::jit::stub_symbols();
    let mut session = crate::DevSession::new(&session_symbols);
    let mut steps = vec![];
    let loaded = session.load_timed(&program, &mut steps).unwrap();
    let names: Vec<&str> = steps.iter().map(|(step, _)| *step).collect();
    assert_eq!(names, ["compile", "finalize", "unwind", "debug info"]);
    assert!(is_described(loaded.main() as usize as u64));
    let images = jit::registered_images_for_tests();
    let file = object::File::parse(&*images[0]).unwrap();
    let (names, _) = read_dwarf(&file);
    // Other tests may register concurrently, but every image is a whole, parsable program.
    assert!(!names.is_empty());
}

/// A session without debug info registers no image (`VELT_DEV_DEBUG_INFO=0`).
#[test]
fn jit_images_can_be_turned_off() {
    let program = located_fib();
    let session_symbols = super::jit::stub_symbols();
    let mut session = crate::DevSession::new(&session_symbols);
    session.set_debug_info(false);
    let mut steps = vec![];
    let loaded = session.load_timed(&program, &mut steps).unwrap();
    assert!(steps.iter().all(|(step, _)| *step != "debug info"));
    // Code is never freed, so no other test's image can cover this address.
    assert!(!is_described(loaded.main() as usize as u64));
}
