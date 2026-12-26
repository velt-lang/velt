//! Named statics (vir invariant 13): an `Export` static is the link's one copy under its symbol,
//! an `Import` one is another object's, with its contents for reading only.

use velt_vir::vir::*;

use crate::emit_ir;

#[test]
fn named_statics_are_hidden_globals_and_imports_are_available_externally() {
    let mut p = super::vtable_sample();
    p.statics[1].symbol = Some("_Vsvt".into());
    p.statics[1].linkage = Linkage::Export;
    p.statics[0].symbol = Some("_Vstext".into());
    p.statics[0].linkage = Linkage::Import;
    velt_vir::verify(&p).unwrap();
    let ir = emit_ir(&p, "x86_64-unknown-linux-gnu").unwrap();
    for needle in [
        "@\"_Vsvt\" = hidden constant <{ [8 x i8], ptr, ptr, ptr, [8 x i8] }>",
        "ptr @\"_Vstext\", [8 x i8]",
        "@\"_Vstext\" = available_externally hidden constant [2 x i8] c\"hi\"",
    ] {
        assert!(ir.contains(needle), "missing `{needle}` in\n{ir}");
    }
    assert!(!ir.contains("@.s."), "{ir}");
    // Unnamed, they stay private, as before.
    let unnamed = super::vtable_sample();
    let plain = emit_ir(&unnamed, "x86_64-unknown-linux-gnu").unwrap();
    let private = format!("{} = private constant", super::static_name(&unnamed, 1));
    assert!(plain.contains(&private), "{plain}");
}

/// A C variable (`StaticData::c_global`) is declared as C declares an `extern` one: no contents,
/// default visibility, neither constant nor `available_externally`.
#[test]
fn a_c_variable_is_an_external_global() {
    let mut p = super::vtable_sample();
    p.statics.push(StaticData {
        align: 4,
        symbol: Some("tiny_counter".into()),
        linkage: Linkage::Import,
        c_global: true,
        ..Default::default()
    });
    velt_vir::verify(&p).unwrap();
    let ir = emit_ir(&p, "x86_64-unknown-linux-gnu").unwrap();
    let line = ir
        .lines()
        .find(|l| l.starts_with("@\"tiny_counter\""))
        .unwrap_or_else(|| panic!("no `tiny_counter` in\n{ir}"));
    assert_eq!(line, "@\"tiny_counter\" = external global i8, align 4");
}

/// An unnamed static's name comes from its contents, not its index: a static added in front
/// (a new string of the program) renames none of the others, so the modules of codegen units
/// that use only those stay the same (and come from the build cache).
#[test]
fn unnamed_statics_keep_their_names_when_others_are_added() {
    let p = super::vtable_sample();
    let names = crate::statics::static_names(&p);
    let mut q = p.clone();
    q.statics.insert(
        0,
        velt_vir::vir::StaticData {
            bytes: b"a new string".to_vec(),
            align: 1,
            relocs: vec![],
            mutable: None,
            symbol: None,
            linkage: Linkage::Internal,
            c_global: false,
            address_free: false,
            position: false,
            place: None,
        },
    );
    // References to the old statics move up by one.
    for s in &mut q.statics {
        for (_, target) in &mut s.relocs {
            if let velt_vir::vir::Const::Static(id) = target {
                id.0 += 1;
            }
        }
    }
    let renamed = crate::statics::static_names(&q);
    assert_eq!(
        &renamed[1..],
        &names[..],
        "the old statics keep their names"
    );
    assert!(!names.contains(&renamed[0]));
    // Equal contents get distinct names, in order.
    let mut twins = p.clone();
    twins.statics.push(p.statics[0].clone());
    let twin_names = crate::statics::static_names(&twins);
    let last = twin_names.last().expect("statics");
    assert_eq!(*last, format!("{}.1", names[0]));
}

/// Another object's static atomic (a process static a prebuilt hook object imports) is declared
/// as C declares an `extern` variable: default visibility and not `dso_local`, so the code reaches
/// it through the GOT and the object links into a shared library too (`velt dev`'s hook library,
/// whose word is `velt`'s); a hidden one fails that link.
#[test]
fn an_imported_static_atomic_is_an_external_global() {
    let mut p = super::vtable_sample();
    p.statics.push(StaticData {
        bytes: vec![0; 8],
        align: 8,
        mutable: Some(7),
        symbol: Some("velt_process_str_epoch".into()),
        linkage: Linkage::Import,
        ..Default::default()
    });
    velt_vir::verify(&p).unwrap();
    let ir = emit_ir(&p, "x86_64-unknown-linux-gnu").unwrap();
    let line = ir
        .lines()
        .find(|l| l.starts_with("@\"velt_process_str_epoch\""))
        .unwrap_or_else(|| panic!("no `velt_process_str_epoch` in\n{ir}"));
    assert_eq!(
        line,
        "@\"velt_process_str_epoch\" = external global [8 x i8], align 8"
    );
}

/// On Windows the imported word is `dllimport`: a DLL (`velt dev`'s hook library) reads it through
/// its import address table, which the loader fills from `velt.exe`'s export; a static link makes
/// that slot itself.
#[test]
fn an_imported_static_atomic_is_dllimport_on_windows() {
    let mut p = super::vtable_sample();
    p.statics.push(StaticData {
        bytes: vec![0; 8],
        align: 8,
        mutable: Some(7),
        symbol: Some("velt_process_str_epoch".into()),
        linkage: Linkage::Import,
        ..Default::default()
    });
    velt_vir::verify(&p).unwrap();
    let ir = emit_ir(&p, "x86_64-pc-windows-msvc").unwrap();
    let line = ir
        .lines()
        .find(|l| l.starts_with("@\"velt_process_str_epoch\""))
        .unwrap_or_else(|| panic!("no `velt_process_str_epoch` in\n{ir}"));
    assert_eq!(
        line,
        "@\"velt_process_str_epoch\" = external dllimport global [8 x i8], align 8"
    );
}
