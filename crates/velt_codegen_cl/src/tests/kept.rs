//! Functions kept between builds (`crate::kept`): the object they make again is the one they came
//! from, and their code runs in another program, where nothing has the numbers it had. A damaged
//! one is refused.

use std::collections::BTreeMap;
use std::sync::Mutex;

use object::{Object, ObjectSection};
use velt_vir::vir::*;

use super::jit::run_keeping;
use super::objects::TARGETS;
use super::{programs, static_atomic};
use crate::{emit_object_keeping, Code, CodeTarget, CodegenOptions, KeptCode};
use crate::{CodeLines, CodePosition, Extent, Hole, Placed, TypeName};

/// Kept code by function symbol. A static's name is its number.
#[derive(Default)]
pub(super) struct Store {
    /// What to hand out; the others are compiled and end up in `made`.
    has: BTreeMap<String, Code>,
    /// The program's function symbols.
    symbols: Vec<String>,
    /// Where they are: as far as their own lines go.
    pub(super) extents: Vec<Option<Extent>>,
    /// Whether statics whose address counts have a name.
    names: bool,
    made: Mutex<BTreeMap<String, Result<Code, String>>>,
}

impl Store {
    pub(super) fn of(program: &Program, has: BTreeMap<String, Code>) -> Store {
        Store {
            has,
            symbols: program.funcs.iter().map(|f| f.symbol.clone()).collect(),
            extents: program.funcs.iter().map(extent).collect(),
            names: true,
            made: Mutex::default(),
        }
    }

    pub(super) fn made(self) -> BTreeMap<String, Code> {
        let made = self.made.into_inner().unwrap();
        let made = made.into_iter().map(|(name, code)| match code {
            Ok(code) => (name, code),
            Err(why) => panic!("`{name}` can't be kept: {why}"),
        });
        made.collect()
    }
}

/// The definition of `f`: from its first place to the last line it has in that file.
fn extent(f: &Function) -> Option<Extent> {
    let start = f.first_loc()?;
    let vars = f.locals.iter().filter_map(|l| Some(l.debug()?.decl));
    let locs = f.locs.iter().flatten().flatten().copied().chain(vars);
    let own = locs.filter(|l| l.file == start.file).map(|l| l.line);
    let start = SrcLoc {
        line: own.clone().min()?,
        ..start
    };
    let last = own.max()?;
    Some(Extent { start, last })
}

impl KeptCode for Store {
    fn code(&self, func: FuncId) -> Option<&Code> {
        self.has.get(&self.symbols[func.0 as usize])
    }
    fn extent(&self, func: FuncId) -> Option<Extent> {
        self.extents.get(func.0 as usize).copied().flatten()
    }
    fn table(&self, name: &[u8]) -> Option<StaticId> {
        Some(StaticId(u32::from_le_bytes(name.try_into().ok()?)))
    }
    fn wants(&self, _: FuncId) -> bool {
        true
    }
    fn table_name(&self, table: StaticId) -> Option<Vec<u8>> {
        self.names.then(|| table.0.to_le_bytes().to_vec())
    }
    fn made(&self, func: FuncId, code: Result<Code, String>) {
        let name = self.symbols[func.0 as usize].clone();
        assert!(self.made.lock().unwrap().insert(name, code).is_none());
    }
}

pub(super) fn emit(program: &Program, target: &str, optimize: bool, store: &Store) -> Vec<u8> {
    let opts = CodegenOptions {
        target: target.into(),
        optimize,
        cpu: None,
        library: false,
    };
    let mut program = program.clone();
    let made = emit_object_keeping(&mut program, &opts, None, store, &mut vec![]);
    made.unwrap_or_else(|e| panic!("{target}: {e}")).0
}

/// [`emit`] in a debug build, where it may fail.
pub(super) fn try_emit(program: &Program, target: &str, store: &Store) -> Result<Vec<u8>, String> {
    let opts = CodegenOptions {
        target: target.into(),
        optimize: false,
        cpu: None,
        library: false,
    };
    let mut program = program.clone();
    let made = emit_object_keeping(&mut program, &opts, None, store, &mut vec![]);
    made.map(|(object, _)| object)
}

/// Every kind of code the backend makes: the test programs, thread-locals, static atomics, a
/// cleanup pad, source lines.
fn all() -> Vec<(&'static str, Program)> {
    let mut all: Vec<_> = (programs::all().into_iter())
        .map(|p| (p.name, p.program))
        .collect();
    // Every other static is one each object may copy.
    for (_, p) in &mut all {
        for s in p.statics.iter_mut().step_by(2) {
            s.address_free = true;
        }
    }
    all.push(("tls", super::tls::program()));
    all.push(("pads", super::eh_pads::padded_call(true)));
    all.push(("word", static_atomic::dev_program(1, false)));
    let named = static_atomic::named_program(1, false, Some("velt_word_x"));
    all.push(("named word", named));
    all.push(("lines", super::kept_lines::located_fib()));
    all.push(("variables", super::kept_lines::typed(0, 24)));
    all
}

/// The code of each section that has some, without its relocations.
fn code_sections(object: &[u8]) -> Vec<(String, Vec<u8>)> {
    let file = object::File::parse(object).unwrap();
    (file.sections())
        .filter(|s| s.kind() == object::SectionKind::Text)
        .map(|s| (s.name().unwrap().into(), s.data().unwrap().to_vec()))
        .collect()
}

/// An object made of kept functions is byte for byte the one they were compiled for, on every
/// target, but for its debug information, which says the same
/// (kept_lines.rs). Without the functions' blocks and the externs
/// only they use, its code is still that.
#[test]
fn kept_functions_make_the_same_object() {
    for (target, ..) in TARGETS {
        for (name, program) in all() {
            for optimize in [false, true] {
                let ctx = format!("{target} {name} optimize={optimize}");
                let first = Store::of(&program, BTreeMap::new());
                let object = emit(&program, target, optimize, &first);
                let store = Store::of(&program, first.made());
                assert_eq!(store.has.len(), program.funcs.len(), "{ctx}");
                for (name, code) in &store.has {
                    code.check()
                        .unwrap_or_else(|e| panic!("{ctx}: `{name}`: {e}"));
                }
                let again = emit(&program, target, optimize, &store);
                match program.files.is_empty() {
                    true => assert!(object == again, "{ctx}"),
                    false => assert!(code_sections(&object) == code_sections(&again), "{ctx}"),
                }
                assert!(store.made.lock().unwrap().is_empty(), "{ctx}: compiled");

                let mut bare = program.clone();
                for f in &mut bare.funcs {
                    f.blocks.clear();
                    f.locs.clear();
                }
                if !(program.statics.iter())
                    .any(|s| s.relocs.iter().any(|r| matches!(r.1, Const::Extern(_))))
                {
                    bare.externs.clear();
                }
                let again = emit(&bare, target, optimize, &store);
                assert!(code_sections(&object) == code_sections(&again), "{ctx}");
            }
        }
    }
}

/// The kept functions of a program and those compiled beside them use one copy of what the program
/// has one of: any half of the functions kept, the object is the one of all compiled, and a static
/// atomic that a kept function (`bump`) changes and a fresh one (`answer`) reads has one word.
#[test]
fn kept_and_fresh_functions_share_what_there_is_one_of() {
    for (target, ..) in TARGETS {
        for (name, program) in all() {
            let first = Store::of(&program, BTreeMap::new());
            let object = emit(&program, target, false, &first);
            let made = first.made();
            for odd in [0, 1] {
                let half = (program.funcs.iter().skip(odd).step_by(2))
                    .map(|f| (f.symbol.clone(), made[&f.symbol].clone()));
                let store = Store::of(&program, half.collect());
                let mixed = emit(&program, target, false, &store);
                let ctx = format!("{target} {name}, kept from {odd}");
                match program.files.is_empty() {
                    true => assert!(object == mixed, "{ctx}"),
                    false => assert!(code_sections(&object) == code_sections(&mixed), "{ctx}"),
                }
                if name == "word" {
                    let file = object::File::parse(&*mixed).unwrap();
                    let data = file
                        .sections()
                        .filter(|s| s.kind() == object::SectionKind::Data);
                    assert_eq!(data.map(|s| s.size()).sum::<u64>(), 8, "{ctx}: one word");
                }
            }
        }
    }
}

/// Code kept from one program runs in another, where every number is another one: a function comes
/// before the kept ones, and the word they share is only theirs, defined once.
#[test]
fn kept_functions_run_in_another_program() {
    for symbol in [None, Some("velt_word_x")] {
        let before = static_atomic::named_program(100, false, symbol);
        let first = Store::of(&before, BTreeMap::new());
        let ran = run_keeping(&before, false, Some(&first)).unwrap();
        assert_eq!(ran, (0, "102\n".into()));
        let mut kept = first.made();
        kept.remove("velt_main");

        let mut other = static_atomic::named_program(5, true, symbol);
        other.statics.clear();
        other.externs.clear();
        for f in &mut other.funcs {
            if kept.contains_key(&f.symbol) {
                f.blocks.clear();
            }
        }
        let store = Store::of(&other, kept);
        let ran = run_keeping(&other, false, Some(&store)).unwrap();
        // `bump` and `answer` use one word, and `answer` is the first program's.
        assert_eq!(ran, (0, "102\n".into()), "{symbol:?}");
    }
}

/// Constants with the same contents are one again, the program's own among them.
#[test]
fn equal_constants_are_one() {
    let (_, mut program) = all().swap_remove(8);
    program
        .statics
        .iter_mut()
        .for_each(|s| s.address_free = true);
    let target = "x86_64-unknown-linux-gnu";
    let first = Store::of(&program, BTreeMap::new());
    let size = emit(&program, target, false, &first).len();
    let kept = first.made();
    let uses = kept.values().map(|c| c.data.len()).sum::<usize>();
    assert!(uses > 1, "the program uses constants");
    let store = Store::of(&program, kept);
    assert_eq!(emit(&program, target, false, &store).len(), size);
}

/// A function using a static whose address counts and that has no name is compiled every time.
#[test]
fn a_static_without_a_name_is_not_kept() {
    let (_, mut program) = all().swap_remove(8);
    program
        .statics
        .iter_mut()
        .for_each(|s| s.address_free = false);
    let mut store = Store::of(&program, BTreeMap::new());
    store.names = false;
    emit(&program, "x86_64-unknown-linux-gnu", false, &store);
    let made = store.made.into_inner().unwrap();
    let refused: Vec<_> = made.values().filter_map(|c| c.as_ref().err()).collect();
    assert!(!refused.is_empty());
    for why in refused {
        assert_eq!(why, "it uses a static whose address counts");
    }
}

/// Start-up code is compiled for the baseline CPU: code of one kind never becomes the other.
#[test]
fn start_up_code_is_kept_as_such() {
    let mut program = programs::math().program;
    let target = "x86_64-unknown-linux-gnu";
    let first = Store::of(&program, BTreeMap::new());
    emit(&program, target, false, &first);
    let plain = first.made();
    let symbol = "velt_main";
    assert_eq!(plain[symbol].fits(&program, func(&program, symbol)), Ok(()));
    program.funcs.iter_mut().for_each(|f| f.baseline = true);
    let first = Store::of(&program, BTreeMap::new());
    let object = emit(&program, target, false, &first);
    let start_up = first.made();
    let refused = plain[symbol].fits(&program, func(&program, symbol));
    assert_eq!(refused, Err("not compiled as start-up code".into()));
    assert_eq!(
        start_up[symbol].fits(&program, func(&program, symbol)),
        Ok(())
    );
    let again = emit(
        &program,
        target,
        false,
        &Store::of(&program, start_up.clone()),
    );
    assert!(object == again);
    let e = try_emit(&program, target, &Store::of(&program, plain)).unwrap_err();
    assert!(e.contains("not compiled as start-up code"), "{e}");
    program.funcs.iter_mut().for_each(|f| f.baseline = false);
    let refused = start_up[symbol].fits(&program, func(&program, symbol));
    assert_eq!(refused, Err("compiled as start-up code".into()));
}

fn func<'a>(program: &'a Program, symbol: &str) -> &'a Function {
    program.funcs.iter().find(|f| f.symbol == symbol).unwrap()
}

/// A function that takes or gives something else than when its caller was compiled is an error in
/// the build, and so is one whose own signature changed; an equal layout under another number is
/// the same.
#[test]
fn another_signature_is_refused() {
    let program = static_atomic::dev_program(1, false);
    let target = "x86_64-unknown-linux-gnu";
    let first = Store::of(&program, BTreeMap::new());
    emit(&program, target, false, &first);
    let mut kept = first.made();
    let callees: Vec<_> = kept["main"].callees().map(|(name, _)| name).collect();
    assert_eq!(callees, ["bump", "answer"]);
    let mut other = program.clone();
    let answer = other.funcs.iter_mut().find(|f| f.symbol == "answer");
    let mut fb = super::FuncBuilder::internal("answer", &[Ty::I64], Ty::I64);
    let b = fb.block();
    fb.term(b, Terminator::Return(super::int(1, Ty::I64)));
    *answer.unwrap() = fb.finish();
    let store = Store::of(&other, kept.clone());
    let e = try_emit(&other, target, &store).unwrap_err();
    assert!(
        e.contains("`answer`") && e.contains("another signature"),
        "{e}"
    );
    kept.retain(|name, _| name == "main");
    let e = try_emit(&other, target, &Store::of(&other, kept)).unwrap_err();
    assert!(
        e.contains("`main`") && e.contains("`answer` has another signature"),
        "{e}"
    );

    let mut f = Function::new(
        "f".into(),
        vec![Ty::Agg(AggId(0))],
        Ty::Unit,
        Linkage::Internal,
    );
    let layout = |size| AggLayout {
        size,
        ..super::str_agg()
    };
    let with = |aggs| Program {
        aggs,
        ..Program::default()
    };
    let shape = crate::call_shape(&with(vec![layout(24)]), &f);
    assert_ne!(shape, crate::call_shape(&with(vec![layout(32)]), &f));
    f.params = vec![Ty::Agg(AggId(1))];
    assert_eq!(
        shape,
        crate::call_shape(&with(vec![layout(32), layout(24)]), &f)
    );
}

/// Two functions that differ only in what their last pointer is for are called differently: a
/// caller shares the slot it hands to an out-pointer.
#[test]
fn an_out_pointer_is_part_of_the_shape() {
    let program = Program::default();
    let shape = |name: Option<&str>, ret| {
        let mut f = Function::new("f".into(), vec![Ty::I64, Ty::Ptr], ret, Linkage::Internal);
        f.locals[1].set_name(name.map(str::to_string));
        crate::call_shape(&program, &f)
    };
    assert_eq!(shape(None, Ty::Unit), shape(Some("p"), Ty::Unit));
    assert_ne!(shape(None, Ty::Unit), shape(Some("ret.out"), Ty::Unit));
    assert_eq!(shape(None, Ty::Bool), shape(Some("ret.out"), Ty::Bool));
}

/// A symbol with a number that only this program gave it names nothing elsewhere: neither that
/// function is kept nor one that calls it.
#[test]
fn a_numbered_duplicate_is_not_kept() {
    let mut program = static_atomic::dev_program(1, false);
    let answer = program.funcs.iter_mut().find(|f| f.symbol == "answer");
    answer.unwrap().symbol = "answer$dup2".into();
    let store = Store::of(&program, BTreeMap::new());
    emit(&program, "x86_64-unknown-linux-gnu", false, &store);
    let made = store.made.into_inner().unwrap();
    let refused: Vec<_> = (made.iter())
        .filter(|(_, code)| code.is_err())
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(refused, ["answer$dup2", "main"]);
}

/// A variable of a type lowering made up, which has no name elsewhere, keeps its function from
/// being kept.
#[test]
fn a_type_without_a_key_is_not_kept() {
    let mut program = super::kept_lines::typed(0, 24);
    program.debug_types[0].key = 0;
    let store = Store::of(&program, BTreeMap::new());
    emit(&program, "x86_64-unknown-linux-gnu", false, &store);
    let made = store.made.into_inner().unwrap();
    for (name, code) in made {
        assert_eq!(
            code.unwrap_err(),
            "a variable's type is this program's alone",
            "{name}"
        );
    }
}

/// Code that calls a function the program doesn't have is an error that names both.
#[test]
fn a_missing_function_is_named() {
    let program = static_atomic::dev_program(1, false);
    let first = Store::of(&program, BTreeMap::new());
    let opts = CodegenOptions {
        target: "x86_64-unknown-linux-gnu".into(),
        optimize: false,
        cpu: None,
        library: false,
    };
    emit(&program, &opts.target, false, &first);
    let mut kept = first.made();
    kept.retain(|name, _| name == "main");
    let main = kept.get_mut("main").unwrap();
    assert!(main
        .relocs
        .iter()
        .any(|r| r.target == CodeTarget::Symbol(0)));
    main.symbols[0] = "gone".into();
    let store = Store::of(&program, kept);
    let mut program = program;
    let made = emit_object_keeping(&mut program, &opts, None, &store, &mut vec![]);
    let e = made.unwrap_err();
    assert!(e.contains("`main`") && e.contains("no `gone`"), "{e}");
}

/// Every part of a kept function that leads elsewhere is refused when it leads nowhere, before a
/// build relies on it.
#[test]
fn a_damaged_function_is_refused() {
    let target = "x86_64-unknown-linux-gnu";
    let mut damaged = 0;
    for (name, program) in all() {
        let first = Store::of(&program, BTreeMap::new());
        emit(&program, target, false, &first);
        for (symbol, code) in first.made() {
            let mut refused = |what: &str, change: &dyn Fn(&mut Code)| {
                let mut code = code.clone();
                change(&mut code);
                assert!(code.check().is_err(), "{name} `{symbol}`: {what}");
                damaged += 1;
            };
            refused("no code", &|c| c.bytes.clear());
            refused("alignment", &|c| c.align = 3);
            refused("unwind", &|c| {
                c.unwind = Some(crate::CodeUnwind::Cranelift(vec![0xff; 3]))
            });
            if let Some(last) = code.relocs.last() {
                let at = last.at as usize;
                refused("cut short", &|c| c.bytes.truncate(at + 1));
                refused("kind", &|c| c.relocs[0].kind = 200);
                refused("target", &|c| {
                    c.relocs[0].target = CodeTarget::Data(1 << 20)
                });
                refused("function", &|c| {
                    c.relocs[0].target = CodeTarget::Lib("x".into())
                });
            }
            if !code.symbols.is_empty() {
                refused("symbols", &|c| c.symbols.clear());
            }
            if !code.data.is_empty() {
                refused("constants", &|c| {
                    c.data.clear();
                    c.relocs.retain(|r| matches!(r.target, CodeTarget::Data(_)));
                    if c.relocs.is_empty() {
                        c.align = 0;
                    }
                });
                refused("a constant of itself", &|c| {
                    c.data[0].bytes = vec![0; 8];
                    c.data[0].relocs = vec![(0, CodeTarget::Data(0))];
                });
            }
            if code.shared.iter().any(|s| !s.import) {
                refused("a word", &|c| c.shared[0].bytes = vec![0; 3]);
            }
            if !code.sites.is_empty() {
                refused("a pad", &|c| c.sites[0].1 = u32::MAX);
            }
            if code.lines.is_some() {
                refused("a file", &|c| c.lines.as_mut().unwrap().files.clear());
            }
        }
    }
    assert!(damaged > 200, "{damaged}");
}

/// A kept function's bytes give it back; cut anywhere, longer or changed, they give another one,
/// which [`Code::check`] and the store's checksum judge, or none, and never a panic.
#[test]
fn a_kept_function_goes_through_bytes() {
    let check = |code: &Code| {
        let bytes = code.to_bytes().unwrap();
        let read = Code::from_bytes(&bytes).unwrap();
        assert_eq!(format!("{read:?}"), format!("{code:?}"));
        for cut in 0..bytes.len() {
            assert!(Code::from_bytes(&bytes[..cut]).is_none(), "cut at {cut}");
        }
        assert!(Code::from_bytes(&[&bytes[..], &[0]].concat()).is_none());
        for at in 0..bytes.len() {
            for change in [1, 0x80, 0xff] {
                let mut other = bytes.clone();
                other[at] ^= change;
                if let Some(code) = Code::from_bytes(&other) {
                    let _ = code.check();
                }
            }
        }
    };
    for (target, ..) in TARGETS {
        for (_, program) in all() {
            let first = Store::of(&program, BTreeMap::new());
            emit(&program, target, false, &first);
            first.made().values().for_each(check);
        }
    }
    check(&every_kind());
}

/// A `Code` with every kind of part, some of which the test programs don't have.
fn every_kind() -> Code {
    let ext = |c_abi| ExternFn {
        symbol: "c".into(),
        params: vec![Ty::Ptr, Ty::F64, Ty::V128],
        ret: Ty::Unit,
        noreturn: true,
        host: None,
        c_decl: Some("a.velt:1:2".into()),
        variadic: true,
        c_abi,
    };
    let params = vec![
        CParam::Sret { size: 24, align: 8 },
        CParam::ByVal {
            size: 32,
            align: 16,
        },
        CParam::Value,
    ];
    let abi = |ret| CAbi {
        params: params.clone(),
        ret,
        fixed: Some(2),
    };
    let targets = [
        CodeTarget::Own(300),
        CodeTarget::Symbol(1),
        CodeTarget::Data(2),
        CodeTarget::Shared(3),
        CodeTarget::Table(4),
        CodeTarget::Lib("FloorF64".into()),
        CodeTarget::Known("CoffTlsIndex".into()),
    ];
    let addends = [i64::MIN, i64::MAX, -1, 0, -4, 64, 1];
    let relocs = (targets.iter().zip(addends)).map(|(target, addend)| crate::CodeReloc {
        at: u32::MAX,
        kind: 4,
        addend,
        target: target.clone(),
    });
    Code {
        shape: u32::MAX,
        baseline: true,
        moves: true,
        line: 12,
        positions: vec![CodePosition {
            before: "no way at a.velt".into(),
            below: -3,
            column: 7,
        }],
        shapes: vec![7, 0],
        bytes: vec![0x90; 300],
        align: 16,
        relocs: relocs.collect(),
        symbols: vec!["f".into(), "é".into()],
        externs: vec![
            ext(None),
            ext(Some(abi(CRet::Value))),
            ext(Some(abi(CRet::Words))),
        ],
        tables: vec![vec![0xff, 0], vec![]],
        unwind: Some(crate::CodeUnwind::WindowsX64(vec![1, 2])),
        sites: vec![(1, 2)],
        pad_calls: crate::PadCalls {
            slot: -24,
            rets: vec![3],
        },
        shared: vec![crate::SharedStatic {
            id: Some(u64::MAX),
            symbol: None,
            import: false,
            c_global: true,
            bytes: vec![0; 8],
            align: 8,
        }],
        lines: Some(CodeLines {
            files: vec!["a.velt".into()],
            entry: Placed {
                bytes: vec![0; 64],
                holes: vec![
                    (0, Hole::Address(u32::MAX)),
                    (8, Hole::File(0)),
                    (11, Hole::Own(1)),
                    (15, Hole::Type(0)),
                    (19, Hole::Ranges(300)),
                    (23, Hole::Line(-1)),
                    (27, Hole::Down(i32::MIN)),
                    (32, Hole::Up(i32::MAX)),
                ],
            },
            types: vec![TypeName {
                key: u128::MAX - 1,
                held: Some(Ty::F64),
            }],
            ..CodeLines::default()
        }),
        ..Code::default()
    }
}

/// What only one program or no native program has isn't written.
#[test]
fn what_no_other_program_has_is_not_written() {
    let mut code = every_kind();
    code.externs[0].ret = Ty::Agg(AggId(0));
    assert!(code.to_bytes().is_none());
}
