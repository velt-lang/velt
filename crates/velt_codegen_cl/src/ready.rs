//! A program's functions compiled before the module is declared ([`compile_functions`]): each goes
//! through what the caller does with it last (the debug passes, the checks: [`Prepare`]) and
//! Cranelift, a small group of functions at a time, and its lowered code is freed. What the steps after it read of a function's code is in its notes
//! (`velt_vir::notes`): which functions nothing reaches, which externs are used. Then the object
//! is made of the program's declarations and the machine code ([`emit_ready`]).

use std::time::Duration;

use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{FuncId, ModuleRelocTarget};
use velt_vir::notes::FnNotes;
use velt_vir::vir;

use crate::abi::validate_aggregates;
use crate::bodies::Program;
use crate::cache::{CacheStats, CodeCache};
use crate::compile::{baseline_isa, compile_function, Compiled, Compiling};
use crate::debug_info::Types;
use crate::function::Target;
use crate::ids::Func;
use crate::module::{How, Naming};
use crate::{parallel, CodegenOptions, CodegenResult};

/// The compiled functions of a program, by their numbers in it.
pub struct Ready {
    /// `None`: a declaration, or taken.
    funcs: Vec<Option<Box<Compiled>>>,
    notes: Vec<FnNotes>,
    /// The numbers the functions have now, by the ones they were compiled with.
    moved: Option<Vec<Option<vir::FuncId>>>,
}

impl Ready {
    /// What each function refers to, in the numbers they were compiled with.
    pub fn notes(&self) -> &[FnNotes] {
        &self.notes
    }

    /// The caller removed functions from the program and gave the others new numbers: `to`, by the
    /// old ones, `None` for a removed function, which no other refers to.
    pub fn renumbered(&mut self, to: Vec<Option<vir::FuncId>>) {
        let mut at = 0..;
        self.funcs
            .retain(|_| at.next().is_some_and(|i: usize| to[i].is_some()));
        self.moved = Some(to);
    }

    /// The code of the function that is number `at` now.
    pub(crate) fn take(&mut self, at: vir::FuncId) -> CodegenResult<Box<Compiled>> {
        let func = self.funcs.get_mut(at.0 as usize).and_then(Option::take);
        let mut func = func.ok_or_else(|| format!("ICE: function #{} is not compiled", at.0))?;
        let Some(moved) = &self.moved else {
            return Ok(func);
        };
        for r in &mut func.code.relocs {
            let ModuleRelocTarget::User {
                namespace: 0,
                index,
            } = &mut r.name
            else {
                continue;
            };
            if let Some(Func::Vir(n)) = Func::of(FuncId::from_u32(*index)) {
                let to = moved.get(n as usize).copied().flatten();
                let to = to.ok_or_else(|| format!("ICE: code names function #{n}, now removed"))?;
                *index = Func::Vir(to.0).id().as_u32();
            }
        }
        Ok(func)
    }

    /// For each extern of `program`: whether a function that is left or a static uses it.
    pub(crate) fn used_externs(&self, program: &vir::Program) -> Vec<bool> {
        let left = (self.notes.iter().enumerate()).filter(|(i, _)| match &self.moved {
            Some(to) => to[*i].is_some(),
            None => true,
        });
        let externs = left.flat_map(|(_, n)| n.extern_calls.iter().chain(&n.extern_addresses));
        crate::externs::used_of(program, externs.copied())
    }
}

/// What the caller does with the functions of a program right before they are compiled.
pub trait Prepare: Sync {
    /// The last changes to `func`, function `id` of `program`.
    fn change(&self, program: &vir::Program, id: vir::FuncId, func: &mut vir::Function);
    /// Whether the functions whose code is found in the cache are [checked](Self::check) too. They
    /// have the code of one that was, before it was kept.
    fn check_found(&self) -> bool {
        true
    }
    /// Whether it may be compiled, once it is changed. An `Err` stops the build.
    fn check(
        &self,
        program: &vir::Program,
        id: vir::FuncId,
        func: &vir::Function,
    ) -> Result<(), String>;
}

/// The most functions that go through one step together before the next. Each step's code is much
/// larger than a processor's nearer caches: with a step per function the steps pushed each other
/// out of them, a quarter more instruction misses and 10% more time for the same instructions
/// (#7238). From 128 on nothing is left of that.
const GROUP: usize = 256;

/// How many groups the threads share when the program is too small for that size.
const GROUPS: usize = 64;

/// Prepare and compile every function of `program` that has code, on every core, and free its code.
/// What is left of the program is its declarations. Of several errors the first function's is given.
pub fn compile_functions(
    program: &mut vir::Program,
    opts: &CodegenOptions,
    cache: Option<&dyn CodeCache>,
    prepare: &dyn Prepare,
) -> CodegenResult<Ready> {
    let isa = crate::isa::make_isa(&opts.target, opts.cpu.as_deref(), opts.optimize, false)?;
    let naming = Naming::Program;
    validate_aggregates(program)?;
    let count = program.funcs.len();
    let coded: Vec<bool> = (program.funcs.iter())
        .map(|f| f.linkage != vir::Linkage::Import)
        .collect();
    let (program, bodies) = Program::Freeing(program).split(coded.iter().copied(), true);
    let numbers = (0..count as u32).filter(|&i| coded[i as usize]);
    let numbers: Vec<vir::FuncId> = numbers.map(vir::FuncId).collect();
    let target = Target::of(&*isa, program, &naming);
    let base_isa = baseline_isa(&*isa, program, &naming)?;
    let base_target = base_isa.as_deref().map(|i| Target::of(i, program, &naming));
    let types = Types::new(program);
    let with = Compiling {
        program,
        cache,
        types: &types,
        check: (!prepare.check_found()).then_some(prepare),
    };
    let size = numbers.len().div_ceil(GROUPS).clamp(1, GROUP);
    let groups: Vec<&[vir::FuncId]> = numbers.chunks(size).collect();
    // A group's functions through each step, up to the first one with an error.
    let compile = |builder_ctx: &mut FunctionBuilderContext, g: usize| {
        let mut funcs = Vec::with_capacity(size);
        for (k, &at) in groups[g].iter().enumerate() {
            let Some(mut func) = bodies.take(g * size + k) else {
                return Err(format!("ICE: the code of function #{} is gone", at.0));
            };
            prepare.change(program, at, &mut func);
            funcs.push((at, func));
        }
        let mut refused = None;
        let now = match with.check {
            Some(_) => &funcs[..0],
            None => &funcs[..],
        };
        for (k, (at, func)) in now.iter().enumerate() {
            if let Err(e) = prepare.check(program, *at, func) {
                refused = Some((k, e));
                break;
            }
        }
        let fine = refused.as_ref().map_or(funcs.len(), |(k, _)| *k);
        let mut made = Vec::with_capacity(fine);
        for (at, func) in funcs.into_iter().take(fine) {
            let target = match (func.baseline, &base_target) {
                (true, Some(base)) => base,
                _ => &target,
            };
            let compiled = compile_function(target, &with, at, None, &func, builder_ctx)?;
            made.push((at, Box::new(compiled), FnNotes::of(&func)));
        }
        match refused {
            Some((_, e)) => Err(e),
            None => Ok(made),
        }
    };
    let mut ready = Ready {
        funcs: (0..count).map(|_| None).collect(),
        notes: vec![FnNotes::default(); count],
        moved: None,
    };
    parallel::ordered(
        groups.len(),
        velt_vir::parallel::jobs(),
        FunctionBuilderContext::new,
        compile,
        |_, made: CodegenResult<Vec<_>>| {
            for (at, compiled, notes) in made? {
                ready.funcs[at.0 as usize] = Some(compiled);
                ready.notes[at.0 as usize] = notes;
            }
            CodegenResult::Ok(())
        },
    )?;
    Ok(ready)
}

/// The object of `program`, whose functions are compiled already ([`crate::emit_object_freeing`]).
pub fn emit_ready(
    program: &mut vir::Program,
    opts: &CodegenOptions,
    ready: Ready,
    timings: &mut Vec<(&'static str, Duration)>,
) -> Result<(Vec<u8>, CacheStats), String> {
    let how = How {
        cache: None,
        kept: None,
        ready: Some(ready),
        jobs: 1,
    };
    crate::emit_object_from(Program::Freeing(program), opts, how, timings)
}
