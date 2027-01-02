//! Cleanup pads in an object for Windows x64 (crate::eh_pads): a function with a call that has a
//! pad names `velt_eh_pad_handler` in its `UNWIND_INFO`, whose data is where the slot in its frame
//! is and the call's return address; the call is a plain call, and the check after it reads the
//! slot. tests/eh.rs runs such calls in the JIT. A
//! program without pads, and an object for another target, get none of it.

use object::{Object, ObjectSection, ObjectSymbol};

use super::*;
use crate::{emit_object, CodegenOptions};

/// `outer()` calls `inner()` with a cleanup pad that resumes; `velt_main` calls `outer()`.
/// `pads`: the call has its unwind edge and the program declares `velt_eh_resume`.
pub(super) fn padded_call(pads: bool) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let mut inner = FuncBuilder::internal("inner", &[], Ty::I64);
    let b = inner.block();
    inner.term(b, Terminator::Return(int(7, Ty::I64)));
    let inner = pb.add(inner.finish());

    let mut outer = FuncBuilder::internal("outer", &[], Ty::I64);
    let r = outer.local(Ty::I64);
    let (entry, next) = (outer.block(), outer.block());
    let unwind = pads.then(|| {
        let (params, ret) = velt_vir::eh::resume_signature();
        let resume = pb.ext(velt_vir::eh::RESUME, &params, ret, true);
        let (pad, dead) = (outer.block(), outer.block());
        outer.term(
            pad,
            Terminator::Call {
                callee: Callee::Extern(resume),
                args: vec![],
                dest: None,
                next: dead,
                unwind: None,
            },
        );
        outer.term(dead, Terminator::Unreachable);
        pad
    });
    outer.term(
        entry,
        Terminator::Call {
            callee: Callee::Func(inner),
            args: vec![],
            dest: Some(Place::local(r)),
            next,
            unwind,
        },
    );
    outer.term(next, Terminator::Return(copy_local(r)));
    let outer = pb.add(outer.finish());

    let (mut main, b) = main_fb();
    let r = main.local(Ty::I64);
    let cur = main.call(b, Callee::Func(outer), vec![], Some(Place::local(r)));
    pb.add(finish_main(main, cur, 0));
    pb.p
}

fn object_for(program: &Program, target: &str) -> Vec<u8> {
    let opts = CodegenOptions {
        target: target.into(),
        optimize: false,
        cpu: None,
        library: false,
    };
    emit_object(program, &opts).unwrap()
}

/// The `.xdata` record of `name` and the relocations inside it: (offset in the record, symbol
/// name, addend in the section data).
fn record_of(file: &object::File, name: &str) -> (Vec<u8>, Vec<(usize, String, u32)>) {
    let pdata = file.section_by_name(".pdata").unwrap();
    let pdata_bytes = pdata.data().unwrap();
    let xdata = file.section_by_name(".xdata").unwrap();
    let xdata_bytes = xdata.data().unwrap();
    let symbol_name = |reloc: &object::Relocation| {
        let object::RelocationTarget::Symbol(s) = reloc.target() else {
            panic!("a relocation without a symbol");
        };
        file.symbol_by_index(s).unwrap().name().unwrap().to_string()
    };
    let addend_at =
        |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    // The `.pdata` entry of `name`: its function's relocation at 0, its record's at 8.
    let mut entry = None;
    for (offset, reloc) in pdata.relocations() {
        if offset % 12 == 0 && symbol_name(&reloc) == name {
            entry = Some(offset as usize);
        }
    }
    let entry = entry.unwrap_or_else(|| panic!("no .pdata entry for `{name}`"));
    let start = addend_at(pdata_bytes, entry + 8) as usize;
    let mut starts: Vec<usize> = (0..pdata_bytes.len() / 12)
        .map(|i| addend_at(pdata_bytes, i * 12 + 8) as usize)
        .filter(|&s| s > start)
        .collect();
    starts.sort();
    let end = starts.first().copied().unwrap_or(xdata_bytes.len());
    let record = xdata_bytes[start..end].to_vec();
    let relocs = (xdata.relocations())
        .filter(|(o, _)| (start..end).contains(&(*o as usize)))
        .map(|(o, r)| {
            let at = o as usize;
            (at - start, symbol_name(&r), addend_at(xdata_bytes, at))
        })
        .collect();
    (record, relocs)
}

#[test]
fn a_call_with_a_pad_is_checked_under_the_handler() {
    let bytes = object_for(&padded_call(true), "x86_64-pc-windows-msvc");
    let file = object::File::parse(&*bytes).unwrap();
    let (record, relocs) = record_of(&file, "outer");
    assert_eq!(record[0], 0x01 | 0x08, "version 1, UNW_FLAG_EHANDLER");
    assert_eq!(record[3] & 0x0f, 5, "frame register rbp");
    let codes = usize::from(record[2]).div_ceil(2) * 2;
    let at = 4 + 2 * codes;
    // The handler, the slot's place, one call.
    assert_eq!(relocs[0].0, at);
    assert_eq!(relocs[0].1, "velt_eh_pad_handler");
    let word = |i: usize| u32::from_le_bytes(record[i..i + 4].try_into().unwrap());
    let slot = word(at + 4) as i32 - i32::from(record[3] >> 4) * 16;
    assert!(
        slot < 0 && slot % 8 == 0,
        "in the frame, below `rbp`: {slot}"
    );
    assert_eq!(word(at + 8), 1);
    assert_eq!(relocs.len(), 2);
    let (offset, symbol, ret) = &relocs[1];
    assert_eq!((*offset, symbol.as_str()), (at + 12, "outer"));
    // The address is a call's return address: `call rel32` ends there.
    let outer = file.symbols().find(|s| s.name() == Ok("outer")).unwrap();
    let text = file
        .section_by_index(outer.section_index().unwrap())
        .unwrap();
    let code = &text.data().unwrap()[outer.address() as usize..];
    assert_eq!(code[*ret as usize - 5], 0xE8, "call rel32 before {ret}");
    // `mov qword [rsp + ...], 0`: the slot is empty before the call.
    let before = &code[..*ret as usize - 5];
    let store = [0x48, 0xC7, 0x44, 0x24];
    let stored = before.windows(4).any(|w| w == store) && before.ends_with(&[0; 4]);
    assert!(stored, "{before:x?} leaves the slot as it is");
    // `RtlUnwindEx` for the handler.
    for name in ["RtlUnwindEx", "RaiseException"] {
        assert!(
            file.symbols().any(|s| s.name() == Ok(name)),
            "`{name}` in the object"
        );
    }
    // `inner` has no pads: its record names no handler.
    let (inner, _) = record_of(&file, "inner");
    assert_eq!(inner[0], 0x01);
}

#[test]
fn a_program_without_pads_gets_no_handler() {
    let bytes = object_for(&padded_call(false), "x86_64-pc-windows-msvc");
    let file = object::File::parse(&*bytes).unwrap();
    let (record, relocs) = record_of(&file, "outer");
    assert_eq!(record[0], 0x01);
    assert!(relocs.is_empty());
    for name in ["velt_eh_pad_handler", "RtlUnwindEx"] {
        assert!(!file.symbols().any(|s| s.name() == Ok(name)), "`{name}`");
    }
}

#[test]
fn other_targets_keep_their_landing_pads() {
    let bytes = object_for(&padded_call(true), "x86_64-unknown-linux-gnu");
    let file = object::File::parse(&*bytes).unwrap();
    for name in ["velt_eh_pad_handler", "RtlUnwindEx"] {
        assert!(!file.symbols().any(|s| s.name() == Ok(name)), "`{name}`");
    }
    assert!(file.symbols().any(|s| s.name() == Ok("_Unwind_Resume")));
}
