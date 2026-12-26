//! Compiling a prebuilt hook module's object (`prebuilt`'s module docs): the module, with what it
//! reaches, in a world of its own.
//!
//! The world is a program whose root sits in the std root, as a source generator host's does
//! (std code, which may import the hooks' internal module), and calls each `prebuilt` hook of the
//! module once: what the hooks need of std is loaded, checked and lowered as in any program, and
//! decided by nothing but std. After lowering, each hook's function is the object's entry point
//! under `prebuilt::symbol` (exported, with the parameter attributes no caller can be held to:
//! no `noalias`, `readonly` or `frozen`); every other function is internal to the object, and
//! the root's `main` goes. The rest is optimized with the entry points' callers unknown, as the
//! std cache's objects are, and compiled by LLVM into one object.
//!
//! Refused (no object, and builds load the module as before): an entry point whose signature is
//! not what `prebuilt.rs` says crosses, and code with state a program shares with it, which a
//! copy in the object would split in two: module state (`velt_module_state`, the executor's
//! module hooks and the blocks of module_blocks.velt: [`holds_no_module_state`]), thread-local
//! values (`velt_tls_*`), static atomics (process statics such as `STR_EPOCH` among them) and
//! named statics. The exceptions are state of the module's own: the thread-local values and
//! static atomics declared in its private modules (`prebuilt.rs` "State"), which no program that
//! links the object loads ([`own_state`]), and the blocks of module state in module_blocks.velt's
//! own object; and std's process statics, whose words the object imports from the program
//! ([`import_process_statics`]), which defines them and hands the runtime their addresses.
//!
//! The writer of stdout and stderr is the program's state too, which nearly every world reaches:
//! its hooks (`prebuilt::calls_out`) are declared in the world, not compiled ([`declare_calls_out`]),
//! so the object calls the program's, and nothing else outside the object
//! ([`calls_nothing_else`]). So on a JS host, whose writer is std's too (out_js.velt).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use velt_common::hook_sig::{Mode, Sig, T};
use velt_common::std_hooks::{prebuilt, HOOKS};
use velt_vir::vir::{self, Callee, Const, Linkage, Operand, Terminator, Ty};

use crate::driver::heap_hooks::ObjectHeap;
use crate::driver::sema_stage::check_program;
use crate::driver::{BuildOptions, CheckScope, Session};

/// A compiled object, its entry points' signatures and the std files it was compiled from.
pub(super) struct Built {
    pub object: Vec<u8>,
    /// `prebuilt::entry_line` of each entry point.
    pub entries: Vec<String>,
    /// Build-stamp `file` entries of the std files its world loaded.
    pub files: Vec<String>,
    /// The externs of the thread-local values its code uses (its module's own: [`own_state`]),
    /// which the program linking it defines.
    pub tls: Vec<String>,
    /// The symbols of the process statics its code uses (`prebuilt::static_symbol`), whose words
    /// the program linking it defines.
    pub statics: Vec<String>,
    /// What of the object a running program holds ([`held`]): `velt dev` keeps such a module
    /// compiled into the program (`prebuilt_jit.rs`).
    pub held: Vec<String>,
    /// What each entry reaches outside the object (`outside::object_reaches`).
    pub reach: Vec<String>,
}

/// Compile object `module_entry` (the std module table entry naming it, `prebuilt::object_of`:
/// the hooks of its modules) for `target` and
/// `cpu`, from the std at `std_root`, allocating as `heap` says (`heap_hooks::prebuilt_heap`).
pub(super) fn build(
    module_entry: &str,
    std_root: &Path,
    target: &str,
    cpu: Option<&str>,
    heap: ObjectHeap,
) -> Result<Built, String> {
    let (program, plain, mut built) = world(module_entry, std_root, target, cpu, heap)?;
    let cg = velt_codegen_cl::CodegenOptions {
        target: target.to_string(),
        optimize: true,
        cpu: cpu.map(str::to_string),
    };
    built.object = super::prebuilt_pair::compile(plain.as_ref(), &program, &cg)?;
    Ok(built)
}

/// [`build`]'s world up to code generation: its program, optimized and checked, for the executor's
/// native object the same without cleanup pads, and what [`Built`] says of it but the object
/// (left empty).
fn world(
    module_entry: &str,
    std_root: &Path,
    target: &str,
    cpu: Option<&str>,
    heap: ObjectHeap,
) -> Result<(vir::Program, Option<vir::Program>, Built), String> {
    let wasm = velt_codegen_llvm::is_wasm(target);
    let host = super::shipped::js_host(target);
    let hooks: Vec<usize> = prebuilt::of_object(module_entry, wasm, host)
        .map(|(i, _)| i)
        .collect();
    if hooks.is_empty() {
        return Err("no prebuilt hook".into());
    }
    // Natively the executor's object also defines std's plain functions (`entries`).
    let with_entries = module_entry == prebuilt::EXECUTOR && !wasm;
    let facts = match with_entries {
        true => super::prebuilt::entries::FACTS,
        false => prebuilt::facts_on(module_entry),
    };
    let mut root = root_source(&hooks, facts)?;
    if with_entries {
        root.push_str(&super::prebuilt::entries::imports());
    }
    let opts = BuildOptions {
        input: std_root.join(format!("__prebuilt_{module_entry}.velt")),
        root_source: Some(root),
        release: true,
        target: Some(target.to_string()),
        cpu: cpu.map(str::to_string),
        ..BuildOptions::default()
    };
    // Std code, checked as a generator host's root is; it links nothing.
    let mut sess = Session::new();
    sess.generator_build = true;
    if with_entries {
        sess.entry_world = true;
    }
    let scope = CheckScope {
        require_main: true,
        ..CheckScope::default()
    };
    let checked = check_program(&mut sess, &opts, &scope);
    let hir =
        checked.map_err(|_| format!("its world does not check:\n{}", sess.render_diagnostics()))?;
    let names = state_names(&hir);
    let mut own = own_state(&names, prebuilt::private(module_entry));
    own.extend(own_state(&names, prebuilt::copied(module_entry)));
    // Thread-local values the program shares, under the same symbols (`prebuilt.rs` "State").
    let mut own_tls = own_state(&names, prebuilt::thread_shared(module_entry));
    own_tls.extend(own.iter().copied());
    let files: Vec<String> = (sess.std_files.iter())
        .map(|&f| sess.sm.get(f))
        .filter(|f| f.path != opts.input)
        .map(|f| super::prebuilt::file_entry(&f.path, f.text()))
        .collect();
    let lower = velt_vir::LowerOptions {
        source_map: Some(&sess.sm),
        std_root: Some(std_root),
        cell_checks: false,
        debug_info: false,
        debug_std: false,
        target: Some(target),
        shapes: false,
        pads: false,
        no_cpu_extensions: false,
        native_threads: &[],
        counted_seed: None,
        jit: false,
        // The objects allocate as the program does: through std's hooks (mimalloc, or on
        // WebAssembly wasi-libc's `malloc`), or through std's checking allocator in a build that
        // links a debug runtime, whose state is the program's (the process static `HEAP_CHECK`).
        heap_hooks: true,
        heap_checks: heap == ObjectHeap::Checks,
        cycle_sites: false,
        debug_report: false,
        executor_object: module_entry == prebuilt::EXECUTOR,
        entries: with_entries,
        asked: None,
    };
    let mut program = velt_vir::lower_checked(&hir, &lower).map_err(|d| {
        let shown: Vec<String> = d.iter().map(|d| d.render(&sess.sm)).collect();
        format!("its world does not lower:\n{}", shown.join("\n"))
    })?;
    let roots = match with_entries {
        true => super::prebuilt::entries::roots(&program, &hir),
        false => vec![],
    };
    let (noted, read) = match with_entries {
        true => velt_sema::entries::facts(&hir),
        false => Default::default(),
    };
    super::prebuilt::entries::facts_are_on(&noted, &read)?;
    let (addressed, symbolic, laid_out) = match with_entries {
        true => (
            velt_sema::entries::addressed(&hir),
            velt_sema::entries::symbolic(&hir),
            velt_sema::entries::laid_out(&hir),
        ),
        false => Default::default(),
    };
    drop(hir);
    program.files.clear();
    program.funcs.iter_mut().for_each(|f| f.locs.clear());
    let code = super::share::code(&program);
    let own_names: Vec<String> = program.funcs.iter().map(|f| f.symbol.clone()).collect();
    let mut entries = entry_points(
        &mut program,
        &hooks,
        prebuilt::kept_exports(module_entry, host),
    )?;
    import_process_statics(&mut program);
    if with_entries {
        entries.extend(super::prebuilt::entries::export(
            &mut program,
            roots,
            (&addressed, &symbolic, &laid_out),
            &names,
        )?);
        // Those its world's root notes for it are no program's.
        let own = noted.iter().filter(|n| !facts.contains(&n.as_str()));
        entries.extend(own.map(|n| format!("{}{n}", super::prebuilt::entries::FACT)));
    }
    // Every object calls the program's writer, whose buffers are the program's (#2196), and its
    // end of a panic: their copies would be state of their own.
    let mut calls = declare_calls_out(&mut program)?;
    let lock = module_entry == prebuilt::EXECUTOR;
    // What other objects keep, it calls at their entry points.
    for other in prebuilt::calls_objects(module_entry, wasm) {
        let hooks = prebuilt::of_module(other).map(|(_, h)| (h, prebuilt::symbol(h)));
        calls.extend(declare(&mut program, hooks)?);
    }
    // Before the optimizer inlines what is known by its name.
    let reach = crate::driver::outside::object_reaches(&program, &own_names);
    // What the two say of themselves is one: they differ in the pads alone.
    let mut plain = with_entries.then(|| super::prebuilt_pair::without_pads(&program));
    if !lock && !wasm {
        super::share::by_meaning(&mut program, &code, target, cpu);
    }
    let mut finish = |program: &mut vir::Program| -> Result<_, String> {
        velt_opt::optimize(program, velt_opt::OptLevel::Speed);
        // The start-up check's work is compiled for the baseline CPU, here as in a program
        // (`velt_vir::start_up`).
        velt_vir::start_up::mark_prebuilt_baseline(program);
        // The entry stays declared (`dead_funcs` drops a declaration nothing calls).
        if !program.funcs.iter().any(|f| f.symbol == "velt_main") {
            let main = vir::Function::new("velt_main".into(), vec![], Ty::I32, Linkage::Import);
            program.funcs.push(main);
        }
        let held = held(program);
        if with_entries {
            super::prebuilt::entries::import_words(program, &names);
            own_tls.extend(names.keys());
        }
        shares_nothing(program, &own, &own_tls, &names)?;
        calls_nothing_else(program, &calls)?;
        calls_out_are_externs(program, &calls)?;
        holds_no_module_state(program, prebuilt::private(module_entry), lock)?;
        let tls = thread_locals(program);
        let mut statics = process_statics(program);
        if with_entries {
            statics.extend(super::prebuilt::entries::words(program));
        }
        velt_vir::verify(program).map_err(|errs| errs.join("; "))?;
        Ok((held, tls, statics))
    };
    if let Some(plain) = &mut plain {
        finish(plain)?;
    }
    let (held, tls, statics) = finish(&mut program)?;
    let built = Built {
        object: vec![],
        entries,
        files,
        tls,
        statics,
        held,
        reach,
    };
    Ok((program, plain, built))
}

/// What of the object `program` a running program holds, so that a reload that moved the
/// object's module between the program and `velt dev`'s library would break it: `address <f>`
/// for each function whose address its code takes ([`address_taken`]), and `state <word>` for
/// each word of its own it writes ([`own_words`]), which every version of a `velt dev` program
/// shares in the program's one copy while the library has a copy of its own (a module's blocks
/// of module state, a lock's parked threads, the writer's buffers).
fn held(program: &vir::Program) -> Vec<String> {
    let addresses = address_taken(program)
        .into_iter()
        .map(|f| format!("address {f}"));
    let words = own_words(program).into_iter().map(|w| format!("state {w}"));
    addresses.chain(words).collect()
}

/// The writable words (static atomics) the code of `program` reaches that it defines itself,
/// sorted: by symbol, or by their stable id (`vir::StaticData::mutable`). The process statics it
/// imports from the program ([`import_process_statics`]) are the program's own words.
fn own_words(program: &vir::Program) -> Vec<String> {
    let (_, statics) = reached(program);
    let mut out: Vec<String> = (statics.iter())
        .map(|&s| &program.statics[s])
        .filter(|s| s.linkage != Linkage::Import)
        .filter_map(|s| {
            let id = s.mutable?;
            Some(s.symbol.clone().unwrap_or_else(|| format!("{id:016x}")))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The functions whose address the code of `program` takes, in a body or through a static's
/// relocations, sorted: an exit flush handed to the C library, a thread's end call handed to
/// `pthread_key_create`, a module constant's thunk, a closure. `velt dev` restarts a program
/// when a reload removes such a function from it (velt_codegen_cl `dev/classify.rs`), as moving
/// its module into the hook library would.
fn address_taken(program: &vir::Program) -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    let mut take = |c: &Const| {
        if let Const::Func(g) = c {
            out.insert(program.funcs[g.0 as usize].symbol.clone());
        }
    };
    for f in program.funcs.iter().filter(|f| !f.blocks.is_empty()) {
        super::select::visit(f, &mut |op| {
            if let Operand::Const(c, _) = op {
                take(c);
            }
        });
    }
    for s in &program.statics {
        s.relocs.iter().for_each(|(_, target)| take(target));
    }
    out.into_iter().collect()
}

/// Make the word of each process static the world defines (under its symbol, as every program's:
/// `velt_vir` `static_atomic.rs`) an import of the program's: the runtime bumps the program's
/// word, whose address `velt_main` hands it, so a copy in the object would never change.
fn import_process_statics(program: &mut vir::Program) {
    for s in &mut program.statics {
        let named = s.symbol.as_deref().and_then(prebuilt::of_static_symbol);
        if named.is_some() && s.linkage == Linkage::Export {
            s.linkage = Linkage::Import;
        }
    }
}

/// The symbols of the process statics the code of `program` reaches, sorted.
fn process_statics(program: &vir::Program) -> Vec<String> {
    let (_, statics) = reached(program);
    let mut out: Vec<String> = (statics.iter())
        .filter_map(|&s| program.statics[s].symbol.clone())
        .filter(|sym| prebuilt::of_static_symbol(sym).is_some())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Is `s` a process static's word, imported from the program ([`import_process_statics`])?
fn imported_process_static(s: &vir::StaticData) -> bool {
    s.linkage == Linkage::Import
        && (s.symbol.as_deref()).is_some_and(|sym| prebuilt::of_static_symbol(sym).is_some())
}

/// The world's root: it imports the hooks of `hooks` (each from its module's specifier, under a
/// name of its own: an object may serve several modules, `prebuilt::object_of`) and calls each
/// once, with zeros, `false`s and empty strings (its code is dropped; it only makes them live).
/// Each call is a function's of its own, which `main` calls through a function value: so a hook
/// that never returns (`never`, or code lowering finds ends) leaves the others live, and each is
/// called as a function value, which keeps its ordinary instance, the one lowering calls (a
/// direct call from here would build the instance of a std function that reports its caller's
/// location: velt_vir `track_caller.rs`), except a hook with a `&mut` param, called directly so
/// that its params keep the modes lowering calls it with, its strings in variables. `main` first notes `facts`
/// (`prebuilt::facts_on`), the facts of a program the object's code reads, so that its code takes
/// their paths.
fn root_source(hooks: &[usize], facts: &[&str]) -> Result<String, String> {
    let mut src = String::new();
    for &i in hooks {
        let spec = velt_common::std_modules::specifier(&HOOKS[i].module())
            .ok_or_else(|| format!("{} is not a std module", HOOKS[i].module()))?;
        src.push_str(&format!(
            "import {{ {} as h{i} }} from \"{spec}\";\n",
            HOOKS[i].item
        ));
    }
    let mut calls = vec![];
    for &i in hooks {
        let Sig::Fn(f) = &HOOKS[i].sig else { continue };
        let args: Vec<&str> = (f.params.iter())
            .map(|p| match p.ty {
                T::Str => "\"\"",
                T::Bool => "false",
                _ => "0",
            })
            .collect();
        src.push_str(&format!("\nfunction c{i}(): void {{\n"));
        if f.params.iter().any(|p| p.mode == Mode::BorrowMut) {
            // A hook that modifies an argument is called directly, each such argument a variable
            // of its own: as a function value its modified params would be demoted to borrows
            // (velt_sema `demote_fn_values`), unlike the calls lowering makes, and checked as
            // possibly one value. Each string argument is a variable too: lowering appends a
            // literal itself where std code calls `strAppend` (velt_vir `strbuf_push_literal`),
            // and `""` appends nothing, which left `strAppend` uncalled and unlowered in the
            // world of an object no other hook of which calls it (WebAssembly's, #4694).
            let mut passed = vec![];
            for (k, (p, a)) in f.params.iter().zip(&args).enumerate() {
                if p.mode == Mode::BorrowMut || p.ty == T::Str {
                    src.push_str(&format!("  let a{k} = {a};\n"));
                    passed.push(format!("a{k}"));
                } else {
                    passed.push(a.to_string());
                }
            }
            src.push_str(&format!("  h{i}({});\n}}\n", passed.join(", ")));
        } else {
            src.push_str(&format!(
                "  const f = h{i};\n  f({});\n}}\n",
                args.join(", ")
            ));
        }
        calls.push(format!("c{i}"));
    }
    // The facts of a program its code reads, on for every program (`prebuilt::facts_on`).
    let mut notes = String::new();
    if !facts.is_empty() {
        src.push_str("import { noteStdUse } from \"velt/lang/intrinsics\";\n");
    }
    for fact in facts {
        notes.push_str(&format!("  noteStdUse({fact:?});\n"));
    }
    let also = match facts.contains(&"isolates") {
        true => "  spawn(catches());\n",
        false => "",
    };
    src.push_str(&format!(
        "\nfunction main() {{\n{notes}{also}  const calls: (() => void)[] = [{}];\n  for (const c of calls) {{\n    c();\n  }}\n}}\n",
        calls.join(", ")
    ));
    Ok(src)
}

/// Make each hook of `hooks` an exported entry point under its symbol, and every other function
/// internal (the root's `main` with them, which nothing calls then) but the C functions of
/// `kept` (`prebuilt::kept_exports`, which a JS host's glue calls): their `entry` lines.
fn entry_points(
    program: &mut vir::Program,
    hooks: &[usize],
    kept: &[&str],
) -> Result<Vec<String>, String> {
    let mut entries = vec![];
    let mut is_entry = vec![false; program.funcs.len()];
    for &i in hooks {
        let h = &HOOKS[i];
        let mangled = velt_vir::mangle::mangle(&h.qualified());
        let at = (program.funcs.iter())
            .position(|f| f.symbol == mangled && !f.blocks.is_empty())
            .ok_or_else(|| format!("`{}` was not lowered", h.qualified()))?;
        let f = &mut program.funcs[at];
        let Sig::Fn(sig) = &h.sig else {
            return Err(format!("`{}` is no function", h.name));
        };
        if !crosses(sig, &f.params, f.ret) {
            return Err(format!(
                "`{}` was lowered as {:?} -> {:?}",
                h.name, f.params, f.ret
            ));
        }
        f.symbol = prebuilt::symbol(h);
        f.linkage = Linkage::Export;
        // Its callers are any program's: no whole-program facts about its pointers.
        unknown_callers(f);
        entries.push(super::prebuilt::entry_line(&f.symbol, &f.params, f.ret));
        is_entry[at] = true;
    }
    for (f, entry) in program.funcs.iter_mut().zip(is_entry) {
        if !entry && f.linkage == Linkage::Export && !kept.contains(&f.symbol.as_str()) {
            f.linkage = Linkage::Internal;
        }
    }
    Ok(entries)
}

/// After lowering a program that may link prebuilt objects (`sess.prebuilt`, what the check
/// found): the hooks objects call out to (`prebuilt::calls_out`) exported under their own
/// symbols, with no facts about their pointers from the program's calls, before the optimizer,
/// which then keeps each whole (it may still inline it into the program's own callers).
pub(in crate::driver) fn export_calls_out(sess: &Session, program: &mut vir::Program) {
    if sess.prebuilt.is_empty() {
        return;
    }
    for h in prebuilt::calls_out() {
        let symbol = velt_vir::mangle::mangle(&h.qualified());
        let defined =
            (program.funcs.iter_mut()).find(|f| f.symbol == symbol && !f.blocks.is_empty());
        if let Some(f) = defined {
            f.linkage = vir::Linkage::Export;
            unknown_callers(f);
        }
    }
}

/// Make each hook of `prebuilt::calls_out` that the world lowered a declaration (`Import`) under
/// its own symbol, so that the object calls the program's (`prebuilt.rs` "Calls out") and its
/// state stays there: their symbols. Before the optimizer, which then inlines none of it.
///
/// Each call of one is a call of an extern of the same symbol and signature, which a backend
/// declares with default visibility, where it declares an imported function `hidden` (one
/// executable): a shared library of the objects (`velt dev`'s, `prebuilt_jit.rs`) leaves the
/// symbol to the loader, which finds `velt`'s forward to the running program (src/dev/
/// host.c). A program's link resolves it to the program's exported definition as before.
pub(super) fn declare_calls_out(program: &mut vir::Program) -> Result<Vec<String>, String> {
    let out = prebuilt::calls_out().map(|h| (h, velt_vir::mangle::mangle(&h.qualified())));
    declare(program, out)
}

/// Make each of `hooks` that the world lowered a declaration under the symbol beside it.
fn declare(
    program: &mut vir::Program,
    hooks: impl Iterator<Item = (&'static velt_common::std_hooks::Hook, String)>,
) -> Result<Vec<String>, String> {
    let mut calls = vec![];
    for (h, symbol) in hooks {
        let own = velt_vir::mangle::mangle(&h.qualified());
        let Some(at) = (program.funcs.iter()).position(|f| f.symbol == own) else {
            continue;
        };
        let f = &mut program.funcs[at];
        let Sig::Fn(sig) = &h.sig else {
            return Err(format!("`{}` is no function", h.name));
        };
        if !crosses(sig, &f.params, f.ret) {
            return Err(format!(
                "`{}` was lowered as {:?} -> {:?}",
                h.name, f.params, f.ret
            ));
        }
        f.blocks.clear();
        f.locs.clear();
        f.locals.truncate(f.params.len());
        f.linkage = Linkage::Import;
        f.symbol = symbol.clone();
        unknown_callers(f);
        let extern_fn = vir::ExternFn {
            symbol: symbol.clone(),
            params: f.params.clone(),
            ret: f.ret,
            // The end of a panic (`panic_exit`): its callers' blocks end where it is called.
            noreturn: sig.ret == T::Never,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        };
        let id = vir::ExternId(program.externs.len() as u32);
        program.externs.push(extern_fn);
        let hook = vir::FuncId(at as u32);
        for b in program.funcs.iter_mut().flat_map(|f| f.blocks.iter_mut()) {
            if let Terminator::Call { callee, .. } = &mut b.term {
                if matches!(callee, Callee::Func(id) if *id == hook) {
                    *callee = Callee::Extern(id);
                }
            }
        }
        calls.push(symbol);
    }
    Ok(calls)
}

/// `Err` where a hook of `calls` ([`declare_calls_out`]) is still a function of the optimized
/// `program`: something but a call reaches it, which only a hidden declaration could serve.
fn calls_out_are_externs(program: &vir::Program, calls: &[String]) -> Result<(), String> {
    match (program.funcs.iter()).find(|f| calls.contains(&f.symbol)) {
        Some(f) => Err(format!("`{}` is reached other than by a call", f.symbol)),
        None => Ok(()),
    }
}

/// No facts about `f`'s pointers from its callers or its body: the other side of the call is
/// another unit's.
pub(super) fn unknown_callers(f: &mut vir::Function) {
    for a in &mut f.param_attrs {
        a.noalias = false;
        a.readonly = false;
        a.frozen = false;
    }
}

/// `Err` where the object's code calls a function defined outside it but the program's hooks of
/// `calls` ([`declare_calls_out`]) and `velt_main`, which the program defines.
fn calls_nothing_else(program: &vir::Program, calls: &[String]) -> Result<(), String> {
    let called = |at: usize| {
        (program.funcs.iter().filter(|f| !f.blocks.is_empty())).any(|f| {
            (f.blocks.iter()).any(|b| match &b.term {
                Terminator::Call {
                    callee: Callee::Func(id),
                    ..
                } => id.0 as usize == at,
                _ => false,
            })
        })
    };
    let outside = (program.funcs.iter().enumerate()).find(|(at, f)| {
        f.blocks.is_empty() && f.symbol != "velt_main" && !calls.contains(&f.symbol) && called(*at)
    });
    match outside {
        Some((_, f)) => Err(format!("its code calls `{}`, defined outside it", f.symbol)),
        None => Ok(()),
    }
}

/// Was a hook of signature `sig` lowered as `prebuilt.rs` says it crosses: each number or `bool`
/// a scalar, each `&string` and `&mut string` the caller's address, a `string` result through a
/// trailing out-pointer?
fn crosses(sig: &velt_common::hook_sig::FnSig, params: &[Ty], ret: Ty) -> bool {
    let out = sig.ret == T::Str;
    if params.len() != sig.params.len() + usize::from(out) {
        return false;
    }
    // A `bool` as `Ty::Bool`, a number as a number.
    let scalar = |ty: &T, t: Ty| match ty {
        T::Bool => t == Ty::Bool,
        _ => !matches!(t, Ty::Ptr | Ty::Unit | Ty::V128 | Ty::Agg(_) | Ty::Bool),
    };
    let each = sig.params.iter().zip(params).all(|(p, &t)| match p.mode {
        Mode::Borrow | Mode::BorrowMut => t == Ty::Ptr,
        _ => scalar(&p.ty, t),
    });
    let result = match sig.ret {
        T::Str => params.last() == Some(&Ty::Ptr) && ret == Ty::Unit,
        T::Void | T::Never => ret == Ty::Unit,
        _ => scalar(&sig.ret, ret),
    };
    each && result
}

/// The ids of the state declared in `private` (the module's private modules): its constants'
/// thread-local values and static atomics, named as lowering names them (`velt_vir`
/// `tls::stable_id` of the qualified name and value type) for each type a value can have.
fn own_state(names: &HashMap<u64, String>, private: &[&str]) -> HashSet<u64> {
    let module = |name: &str| name.rsplit_once("::").map(|(m, _)| m.to_string());
    (names.iter())
        .filter(|(_, name)| module(name).is_some_and(|m| private.contains(&m.as_str())))
        .map(|(&id, _)| id)
        .collect()
}

/// Per id a module constant's state goes by (a thread-local value's, a static atomic's: its
/// qualified name and its word's type, `velt_vir::tls::stable_id`), the constant's qualified name.
fn state_names(hir: &velt_sema::hir::Program) -> HashMap<u64, String> {
    use velt_sema::hir::Def;
    const WORDS: [Ty; 11] = [
        Ty::I8,
        Ty::I16,
        Ty::I32,
        Ty::I64,
        Ty::U8,
        Ty::U16,
        Ty::U32,
        Ty::U64,
        Ty::F32,
        Ty::F64,
        Ty::Bool,
    ];
    let mut names = HashMap::new();
    for d in &hir.defs {
        let Def::Global(g) = d else { continue };
        for vt in WORDS {
            let id = velt_vir::tls::stable_id(&format!("{}:{vt:?}", g.name));
            names.insert(id, g.name.clone());
        }
    }
    names
}

/// `Err` where the object's code (its optimized functions with bodies, and the statics they name)
/// holds state a program shares with it (module docs), naming each piece (by its constant, from
/// `names`, [`state_names`]); `own` is the module's own ([`own_state`]), and `own_tls` the
/// thread-local values it may use (`own` and `prebuilt::thread_shared`'s).
fn shares_nothing(
    program: &vir::Program,
    own: &HashSet<u64>,
    own_tls: &HashSet<u64>,
    names: &HashMap<u64, String>,
) -> Result<(), String> {
    let (externs, statics) = reached(program);
    let shared = ["velt_module_state", "velt_tls_"];
    let mut found = std::collections::BTreeSet::new();
    for e in externs.iter().map(|&e| &program.externs[e]) {
        if !shared.iter().any(|s| e.symbol.starts_with(s)) {
            continue;
        }
        match velt_vir::tls::TlsCall::of_symbol(&e.symbol) {
            Some(c) if own_tls.contains(&c.id()) => false,
            Some(c) => match names.get(&c.id()) {
                Some(name) => found.insert(format!("the thread-local value `{name}`")),
                None => found.insert(format!("`{}`", e.symbol)),
            },
            None => found.insert(format!("`{}`", e.symbol)),
        };
    }
    for s in statics.iter().map(|&s| &program.statics[s]) {
        let shared =
            s.linkage != Linkage::Internal || s.mutable.is_some_and(|id| !own.contains(&id));
        if !shared || imported_process_static(s) || super::prebuilt::entries::is_word(s) {
            continue;
        }
        let name = s.mutable.and_then(|id| names.get(&id));
        found.insert(match (name, &s.symbol) {
            (Some(name), _) => format!("the static atomic `{name}`"),
            (None, Some(symbol)) => format!("the named static `{symbol}`"),
            (None, None) => "a static atomic".to_string(),
        });
    }
    match found.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "its code reaches {}",
            found.into_iter().collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The module that keeps the blocks of module state (std/lang/hooks/module_blocks.velt): its
/// canonical path, and what its functions' symbols hold of it (its name, mangled).
const BLOCKS_MODULE: &str = "std/lang/hooks/module_blocks";
const BLOCKS_CODE: &str = "module__blocks";

/// `Err` where the object's code is module state's own, or reaches module state: the executor's
/// module hooks (its lock), module_blocks.velt's functions (the blocks and their table, which a
/// copy in the object would split in two), or a call of that module's entry points
/// (`velt_hook_module_*`, whose object only a program that reaches module state itself links).
/// The exceptions are the objects that keep module state as their own (`private` names
/// module_blocks.velt, `prebuilt.rs` "State"): module_blocks.velt's, and on WebAssembly the
/// executor's (`lock`), which serves both (`prebuilt::EXECUTOR`) and whose module hooks are its lock: the
/// blocks and the lock are their state, which every program reaches through the entry points
/// alone.
fn holds_no_module_state(
    program: &vir::Program,
    private: &[&str],
    lock: bool,
) -> Result<(), String> {
    let own = private.contains(&BLOCKS_MODULE);
    let module_code =
        |s: &str| (!lock && s.contains("schedModule")) || (!own && s.contains(BLOCKS_CODE));
    if let Some(f) = (program.funcs.iter()).find(|f| module_code(&f.symbol) && !f.blocks.is_empty())
    {
        return Err(format!("its code reaches module state (`{}`)", f.symbol));
    }
    let entry = format!("{}module_", prebuilt::PREFIX);
    let (externs, _) = reached(program);
    let calls =
        (externs.iter().map(|&e| &program.externs[e])).find(|e| e.symbol.starts_with(&entry));
    if let Some(e) = calls.filter(|_| !lock) {
        return Err(format!("its code reaches module state (`{}`)", e.symbol));
    }
    Ok(())
}

/// The `velt_tls_*` externs the code of `program` reaches, in their canonical spelling.
fn thread_locals(program: &vir::Program) -> Vec<String> {
    let (externs, _) = reached(program);
    let mut tls: Vec<String> = (externs.iter())
        .filter_map(|&e| velt_vir::tls::TlsCall::of_symbol(&program.externs[e].symbol))
        .map(|c| c.symbol())
        .collect();
    tls.sort();
    tls.dedup();
    tls
}

/// The externs and statics the bodies of `program`'s functions name, directly or through the
/// statics' relocations (the lists keep entries nothing names any more).
fn reached(program: &vir::Program) -> (Vec<usize>, Vec<usize>) {
    let mut externs = std::collections::BTreeSet::new();
    let mut statics = std::collections::BTreeSet::new();
    let mut pending = vec![];
    for f in program.funcs.iter().filter(|f| !f.blocks.is_empty()) {
        super::select::visit(f, &mut |op| match op {
            Operand::Const(Const::Extern(e), _) => {
                externs.insert(e.0 as usize);
            }
            Operand::Const(Const::Static(s), _) => pending.push(s.0 as usize),
            _ => {}
        });
        for b in &f.blocks {
            if let Terminator::Call {
                callee: Callee::Extern(e),
                ..
            } = &b.term
            {
                externs.insert(e.0 as usize);
            }
        }
    }
    while let Some(s) = pending.pop() {
        if !statics.insert(s) {
            continue;
        }
        for (_, target) in &program.statics[s].relocs {
            match target {
                Const::Static(t) => pending.push(t.0 as usize),
                Const::Extern(e) => {
                    externs.insert(e.0 as usize);
                }
                _ => {}
            }
        }
    }
    (externs.into_iter().collect(), statics.into_iter().collect())
}

#[cfg(test)]
#[path = "prebuilt_object_tests.rs"]
mod tests;
