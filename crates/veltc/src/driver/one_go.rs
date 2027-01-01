//! A debug build's functions, optimized, checked, compiled and then freed a group at a time
//! (`velt_opt::DebugPlan`, `velt_codegen_cl::compile_functions`): on every core, and never all of
//! them optimized side by side. Everything that needs the program as a whole comes before it or
//! reads the notes the functions leave.

mod before;
mod compare;
mod key;
#[cfg(test)]
mod key_tests;

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use velt_build_cache::Key;
use velt_codegen_cl::{CodeCache, Keyed, Ready};
use velt_vir::vir;

use before::Before;
use compare::Compare;

use super::{cpu_check, memory, vir_key, BuildError, BuildOptions, Emit, Session};
use crate::backend::Backend;

/// From how many functions on the bodies of a program are put away as lowering makes them, to be taken
/// out again a group at a time. To write one down and read it costs about as much as to verify it, which
/// is nothing beside what the lists of 50,000 take, over 500 MB, and too much for a small program. A
/// debug compiler does it much sooner, so that the tests go this way.
pub(super) const PACKS_AFTER: usize = match cfg!(debug_assertions) {
    true => 256,
    false => 8192,
};

/// Whether a build goes this way: one with Cranelift whose optimized program nobody else reads.
pub(super) fn applies(sess: &Session, opts: &BuildOptions) -> bool {
    !opts.release
        && !opts.report_numbers
        && !sess.generator_build
        && !vir_key::wanted()
        && matches!(opts.emit, Emit::Exe | Emit::Obj)
        && Backend::of_build(opts) == Backend::Cranelift
        && !velt_codegen_llvm::is_wasm(&opts.target())
}

/// Optimize and compile `program` (lowered and verified). Its declarations are left, without the
/// functions nothing uses.
pub(super) fn run(
    sess: &mut Session,
    opts: &BuildOptions,
    program: &mut vir::Program,
) -> Result<Ready, BuildError> {
    let (ready, compare) = run_with(sess, opts, program, &Compare::wanted)?;
    if let Some(compare) = compare {
        compare.write().map_err(BuildError::Failed)?;
    }
    Ok(ready)
}

/// Whether functions are compared: given the program and what its build is.
type Comparing<'a> = dyn Fn(&vir::Program, &dyn Fn() -> String) -> Option<Compare> + 'a;

/// [`run`], with the rows of `comparing`'s answer for the program and the build's own part.
fn run_with(
    sess: &mut Session,
    opts: &BuildOptions,
    program: &mut vir::Program,
    comparing: &Comparing,
) -> Result<(Ready, Option<Compare>), BuildError> {
    let t = Instant::now();
    let target = opts.target();
    let required = Backend::Cranelift
        .required_features(&target, opts.cpu.as_deref())
        .map_err(BuildError::Failed)?;
    let cg = velt_codegen_cl::CodegenOptions {
        target: target.clone(),
        optimize: opts.release,
        cpu: opts.cpu.clone(),
        library: false,
    };
    let mut passes = velt_opt::PassTimings::new();
    let mut plan = velt_opt::DebugPlan::new(program, &mut passes);
    // The start-up code, which goes by what it calls once it is optimized (`velt_vir::start_up`).
    velt_vir::start_up::mark_baseline_with(program, &mut |program, id| {
        plan.run_now(program, id, &mut passes);
    });
    sess.record("optimize", t);
    let t = Instant::now();
    let compiled_by = velt_codegen_cl::compiled_by(program, &cg).map_err(BuildError::Failed)?;
    let build = || {
        let compiler = crate::build_cache::compiler_identity();
        let cpu = (&target, &opts.cpu, required, cg.optimize);
        format!("{compiler:?} {cpu:?} {compiled_by}")
    };
    let compare = comparing(program, &build);
    // A comparison is of what is compiled, so it takes nothing.
    let before = match &compare {
        Some(_) => None,
        None => Before::wanted(program, &build),
    };
    sess.record("function keys", t);

    let t = Instant::now();
    memory::give_back_sooner();
    memory::give_back();
    let steps = Steps {
        plan,
        required,
        target,
        passes: Mutex::new(passes),
        failed: Mutex::default(),
        compare,
        before,
    };
    let cache = crate::build_cache::cache().map(crate::build_cache::Functions);
    let cache = cache.as_ref().map(|c| c as &dyn CodeCache);
    let made = velt_codegen_cl::compile_functions(program, &cg, cache, &steps);
    let mut ready = made.map_err(|e| match lock(&steps.failed).first_key_value() {
        Some((_, (when, why))) => {
            BuildError::Ice(format!("VIR verification failed{when}:\n  {why}"))
        }
        None => BuildError::Failed(format!("code generation failed: {e}")),
    })?;
    sess.record("compile", t);
    let passes = lock(&steps.passes).entries().to_vec();
    sess.record_details("compile", &passes);
    if let Some(to) = velt_opt::remove_unused_noted(program, ready.notes()) {
        ready.renumbered(to);
    }
    Ok((ready, steps.compare))
}

/// What a function goes through before it is compiled.
struct Steps {
    plan: velt_opt::DebugPlan,
    /// The build's CPU requirement for `target` (`cpu_check`).
    required: u32,
    target: String,
    /// The time of each pass, over all threads.
    passes: Mutex<velt_opt::PassTimings>,
    /// What the verifier has to say, by function, and of which of its bodies.
    failed: Mutex<BTreeMap<u32, (&'static str, String)>>,
    compare: Option<Compare>,
    before: Option<Before>,
}

impl Steps {
    fn wrong(&self, id: vir::FuncId, when: &'static str, errs: &[String]) -> String {
        let why = errs.join("\n  ");
        lock(&self.failed).insert(id.0, (when, why.clone()));
        why
    }
}

impl velt_codegen_cl::Prepare for Steps {
    fn lowered(
        &self,
        program: &vir::Program,
        id: vir::FuncId,
        func: &vir::Function,
    ) -> Result<(), String> {
        let mut t = velt_opt::PassTimings::new();
        let verified = t.time("verify", || velt_vir::verify_function(program, id, func));
        lock(&self.passes).add(&t);
        verified.map_err(|errs| self.wrong(id, "", &errs))
    }

    fn change(&self, program: &vir::Program, id: vir::FuncId, func: &mut vir::Function) {
        if let Some(compare) = &self.compare {
            compare.before(program, id, func, &self.plan);
        }
        let mut t = velt_opt::PassTimings::new();
        velt_common::ice::noting(
            func,
            |f| (self.plan).run(&program.externs, &program.aggs, id, f, &mut t),
            |f| velt_vir::working_on("optimizing", f),
        );
        cpu_check::fill_function(program, func, self.required, &self.target);
        lock(&self.passes).add(&t);
    }

    fn check(
        &self,
        program: &vir::Program,
        id: vir::FuncId,
        func: &vir::Function,
    ) -> Result<(), String> {
        let mut t = velt_opt::PassTimings::new();
        let verified = t.time("verify", || velt_vir::verify_function(program, id, func));
        lock(&self.passes).add(&t);
        verified.map_err(|errs| self.wrong(id, " after optimization", &errs))
    }

    fn finished(&self, made: &velt_codegen_cl::Finished<'_>) {
        if let Some(compare) = &self.compare {
            compare.finished(made);
        }
    }

    fn before(&self) -> Option<&dyn velt_codegen_cl::Before> {
        self.before.as_ref().map(|_| self as _)
    }
}

impl velt_codegen_cl::Before for Steps {
    fn key(&self, program: &vir::Program, id: vir::FuncId, func: &vir::Function) -> Option<Keyed> {
        let (key, refs) = self.before.as_ref()?.key(self, program, id, func);
        Some((key.0, refs))
    }

    fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        self.before.as_ref()?.get(&Key(*key))
    }

    fn put(&self, key: &[u8; 32], stored: &[u8]) {
        if let Some(before) = &self.before {
            before.put(&Key(*key), stored);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{compile, optimize::optimize_stage};

    /// The object is the one of the whole program optimized first, here with a function nothing
    /// uses.
    #[test]
    fn the_object_is_the_whole_programs() {
        let source = "class P {\n  constructor(public n: number) {}\n}\nfunction main() {\n  \
                      const ps: P[] = [];\n  for (let i = 0; i < 9; i++) ps.push(new P(i % 4));\n  \
                      console.log(ps.map((p) => p.n).join(\",\"));\n}\n";
        let opts = BuildOptions {
            input: "main.velt".into(),
            root_source: Some(source.into()),
            ..Default::default()
        };
        let mut sess = Session::new();
        let mut program =
            compile(&mut sess, &opts).unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()));
        let mut unused = vir::Function::new(
            "unused".into(),
            vec![],
            vir::Ty::Unit,
            vir::Linkage::Internal,
        );
        unused.blocks = vec![vir::BasicBlock {
            stmts: vec![],
            term: vir::Terminator::Return(vir::Operand::Const(vir::Const::Unit, vir::Ty::Unit)),
        }];
        program.funcs.push(unused);
        velt_vir::verify(&program).unwrap_or_else(|e| panic!("{e:?}"));

        let target = opts.target();
        let cg = velt_codegen_cl::CodegenOptions {
            target: target.clone(),
            optimize: false,
            cpu: None,
            library: false,
        };
        let mut whole = program.clone();
        optimize_stage(&mut sess, &opts, &mut whole).unwrap_or_else(|e| panic!("{e:?}"));
        let required = Backend::Cranelift.required_features(&target, None).unwrap();
        cpu_check::fill(&mut whole, required, &target);
        velt_vir::start_up::mark_baseline(&mut whole);
        let (wanted, _) =
            velt_codegen_cl::emit_object_timed(&whole, &cg, None, &mut vec![]).unwrap();

        let ready = run(&mut sess, &opts, &mut program).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(program.funcs.iter().all(|f| f.symbol != "unused"));
        let (object, _) =
            velt_codegen_cl::emit_ready(&mut program, &cg, ready, &mut vec![]).unwrap();
        assert!(object == wanted);
    }

    const SHAPES: &str = "class P {\n  constructor(public n: number) {}\n}\nfunction half(p: P): \
        number {\n  if (p.n === 0) throw new Error(\"none\");\n  return p.n / 2;\n}\nfunction main() \
        {\n  const ps = [new P(3), new P(0)];\n  for (const p of ps) {\n    try {\n      \
        console.log(half(p), JSON.stringify(ps));\n    } catch (e) {\n      console.log(`${e}`);\n    \
        }\n  }\n}\n";

    /// Bodies put away as lowering makes them: from the first, from one on, or none.
    #[test]
    fn bodies_put_away_make_the_same_object() {
        let opts = BuildOptions {
            input: "main.velt".into(),
            root_source: Some(SHAPES.into()),
            ..Default::default()
        };
        let object = |after: usize| {
            let mut sess = Session::new();
            (sess.one_go, sess.packs_after) = (true, Some(after));
            let mut program = compile(&mut sess, &opts)
                .unwrap_or_else(|e| panic!("{e:?}: {}", sess.render_diagnostics()));
            let cg = velt_codegen_cl::CodegenOptions {
                target: opts.target(),
                optimize: false,
                cpu: None,
                library: false,
            };
            let ready = sess.ready.take().expect("compiled");
            velt_codegen_cl::emit_ready(&mut program, &cg, ready, &mut vec![])
                .unwrap()
                .0
        };
        let whole = object(usize::MAX);
        for after in [0, 100] {
            assert!(object(after) == whole, "put away after {after}");
        }
    }

    /// Nobody verifies a body before this: one it compiles is verified first, put away or not.
    #[test]
    fn a_wrong_body_is_told_before_it_is_compiled() {
        let opts = BuildOptions {
            input: "main.velt".into(),
            root_source: Some(SHAPES.into()),
            ..Default::default()
        };
        for put_away in [false, true] {
            let mut sess = Session::new();
            let mut program = compile(&mut sess, &opts)
                .unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()));
            let half = (program.funcs.iter_mut()).find(|f| f.symbol.ends_with("half"));
            let half = half.expect("the function");
            half.blocks[0].term = vir::Terminator::Goto(vir::BlockId(9999));
            if put_away {
                half.pack();
            }
            match run(&mut sess, &opts, &mut program) {
                Err(BuildError::Ice(why)) => {
                    assert!(why.starts_with("VIR verification failed:"), "{why}")
                }
                _ => panic!("a wrong body was compiled"),
            }
        }
    }
}
