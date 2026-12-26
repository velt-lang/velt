//! A build that checks the functions it compiles and not those it finds (`Prepare::check_found`):
//! nothing is kept of one that doesn't pass.

use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::{compile_functions, CodeCache, CodegenOptions, Prepare};

#[derive(Default)]
struct Map(Mutex<HashMap<Vec<u8>, Vec<u8>>>);

impl Map {
    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

impl CodeCache for Map {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn put(&self, key: &[u8], value: &[u8]) {
        self.0.lock().unwrap().insert(key.into(), value.into());
    }
}

/// Verifies, `found` functions too or not.
struct Verifying {
    found: bool,
    checked: Mutex<Vec<String>>,
}

impl Prepare for Verifying {
    fn check_found(&self) -> bool {
        self.found
    }

    fn change(&self, _: &Program, _: FuncId, _: &mut Function) {}

    fn check(&self, program: &Program, id: FuncId, func: &Function) -> Result<(), String> {
        self.checked.lock().unwrap().push(func.symbol.clone());
        velt_vir::verify_function(program, id, func).map_err(|errs| errs.join("; "))
    }
}

/// `half(x) = x / 2`, called from `velt_main`, which reads a static too. Not `valid`: the parameter
/// of `half`, a number, has an attribute of pointers, which no code shows.
fn program(valid: bool) -> Program {
    let (mut pb, _rt) = ProgramBuilder::new();
    let text = pb.stat(b"text");
    let mut fb = FuncBuilder::internal("half", &[Ty::F64], Ty::F64);
    let (x, b, r) = (fb.param(0), fb.block(), fb.local(Ty::F64));
    let half = Rvalue::Binary(BinOp::Div, copy_local(x), float(2.0, Ty::F64));
    fb.assign(b, r, half);
    fb.term(b, Terminator::Return(copy_local(r)));
    let mut f = fb.finish();
    f.param_attrs = vec![velt_vir::vir::ParamAttrs {
        nonnull: !valid,
        ..Default::default()
    }];
    let half = pb.add(f);
    let (mut fb, cur) = main_fb();
    let v = fb.local(Ty::F64);
    let args = vec![float(3.0, Ty::F64)];
    let cur = fb.call(cur, Callee::Func(half), args, Some(Place::local(v)));
    let at = fb.local(Ty::Ptr);
    fb.assign(
        cur,
        at,
        Rvalue::Use(Operand::Const(Const::Static(text), Ty::Ptr)),
    );
    pb.add(finish_main(fb, cur, 0));
    pb.p
}

/// The functions checked, or the error, for a build through `cache`.
fn build(valid: bool, found: bool, cache: Option<&Map>) -> Result<Vec<String>, String> {
    let opts = CodegenOptions {
        target: "x86_64-unknown-linux-gnu".into(),
        optimize: false,
        cpu: None,
    };
    let steps = Verifying {
        found,
        checked: Mutex::default(),
    };
    let cache = cache.map(|c| c as &dyn CodeCache);
    compile_functions(&mut program(valid), &opts, cache, &steps)?;
    let mut checked = steps.checked.into_inner().unwrap();
    checked.sort();
    Ok(checked)
}

#[test]
fn a_function_is_checked_where_it_is_compiled() {
    let both = || Ok(vec!["half".to_string(), "velt_main".to_string()]);
    assert!(velt_vir::verify(&program(true)).is_ok());

    let cache = Map::default();
    for found in [false, true] {
        for cache in [None, Some(&cache)] {
            let refused = build(false, found, cache).unwrap_err();
            assert!(refused.contains("half: param 0 of type f64"), "{refused}");
        }
    }
    // `velt_main` may be there, compiled on another thread.
    assert!(cache.len() <= 1, "code of a function that doesn't pass");

    let cache = Map::default();
    assert_eq!(build(true, false, Some(&cache)), both());
    assert_eq!(cache.len(), 2);
    // The code is that of the valid one, which passed: found, it is looked at only when asked.
    assert_eq!(build(false, false, Some(&cache)), Ok(vec![]));
    assert_eq!(build(true, true, Some(&cache)), both());
    assert!(build(false, true, Some(&cache)).is_err());
}
