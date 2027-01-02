//! Module IR: header, statics (see `statics`), extern declarations, defined functions, the
//! intrinsics they use, and attribute groups. A module holds the whole program, or one codegen
//! unit of it (see `units`).

use rustc_hash::FxHashSet;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use velt_vir::vir::{self, Linkage};

use crate::debug::DebugInfo;
use crate::function::emit_function;
use crate::inlining::Caps;
use crate::kept::{kept_exports, kept_wrappers};
use crate::runtime::{self, Allocator, Effects};
use crate::statics::static_data;
use crate::statics::StaticDefinition;
use crate::target::Target;
use crate::types::{abi_ret, abi_type, escape_bytes, global_name, llvm_type, validate_aggregates};
use crate::units::ready::facts::{told, Facts};
use crate::units::{Shared, Unit};
use crate::CodegenResult;

/// Attribute group of defined functions.
pub(crate) const FN_ATTRS: &str = "#0";
/// Attribute group of the functions C calls (`vir::Function::stops_unwind`): those of
/// [`FN_ATTRS`] and `nounwind`, as their landing pad aborts on an unwind (function/stop_unwind.rs).
/// They keep `uwtable`: the landing pad needs unwind information.
pub(crate) const STOP_UNWIND_ATTRS: &str = "#10";
/// Attribute group of ordinary externs (C functions and the Rust runtime do not unwind into
/// Velt code: Rust `extern "C"` aborts on panic).
const EXTERN_ATTRS: &str = "#1";
/// Attribute group of noreturn externs.
const NORETURN_ATTRS: &str = "#2";
/// Attribute group of runtime functions that touch no memory (see `runtime`).
const PURE_ATTRS: &str = "#3";
/// Attribute group of runtime functions that only read memory.
const READONLY_ATTRS: &str = "#4";
/// Attribute groups of the allocator functions (`runtime::Allocator`).
const ALLOCATOR_ATTRS: [(Allocator, &str); 11] = [
    (Allocator::Alloc, "#5"),
    (Allocator::Realloc, "#6"),
    (Allocator::Free, "#7"),
    (Allocator::AllocWrapper, "#16"),
    (Allocator::MiMalloc, "#11"),
    (Allocator::MiMallocAligned, "#12"),
    (Allocator::MiRealloc, "#13"),
    (Allocator::MiReallocAligned, "#14"),
    (Allocator::MiFree, "#15"),
    (Allocator::MiZalloc, "#17"),
    (Allocator::MiZallocAligned, "#18"),
];

/// Intrinsic declarations requested while translating functions (deduplicated, sorted), and what
/// the functions of a module look up in one table.
#[derive(Default)]
pub(crate) struct Intrinsics {
    declarations: BTreeSet<String>,
    /// Where each thread-local value is in its thread's block (function/tls.rs), made at
    /// the first use of one.
    pub(crate) thread_places: Option<BTreeMap<String, usize>>,
}

impl Intrinsics {
    /// Record that `declaration` (a full `declare ...` line) is needed.
    pub fn need(&mut self, declaration: String) {
        self.declarations.insert(declaration);
    }
}

/// How a function body is emitted into a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Definition {
    /// With its VIR linkage.
    Own,
    /// Defined here and referenced from other units: an internal function becomes `hidden`.
    Shared,
    /// A copy of another unit's function, for inlining only (`available_externally`).
    Import,
}

/// Print the whole program as one module.
pub(crate) fn emit_module(
    program: &vir::Program,
    target: &Target,
    optimized: bool,
) -> CodegenResult<String> {
    emit_module_as(program, target, optimized, false)
}

/// [`emit_module`]; `served`: [`Unit::served`].
pub(crate) fn emit_module_as(
    program: &vir::Program,
    target: &Target,
    optimized: bool,
    served: bool,
) -> CodegenResult<String> {
    validate_aggregates(program)?;
    let imported = |i: &usize| program.funcs[*i].linkage == Linkage::Import;
    let unit = Unit {
        defines: (0..program.funcs.len()).filter(|i| !imported(i)).collect(),
        declares: (0..program.funcs.len()).filter(imported).collect(),
        statics: (0..program.statics.len()).collect(),
        served,
        ..Unit::default()
    };
    emit_unit(program, target, optimized, &unit, &Shared::default())
}

/// Print the module of one codegen unit; `shared`: which definitions other units refer to
/// (empty: none). The caller has checked the program's aggregates (`validate_aggregates`).
pub(crate) fn emit_unit(
    program: &vir::Program,
    target: &Target,
    optimized: bool,
    unit: &Unit,
    shared: &Shared,
) -> CodegenResult<String> {
    let caps = Caps::of(program);
    emit_unit_capped(program, target, optimized, unit, shared, &caps)
}

/// [`emit_unit`] with the program's inlining caps computed once for all its units.
pub(crate) fn emit_unit_capped(
    program: &vir::Program,
    target: &Target,
    optimized: bool,
    unit: &Unit,
    shared: &Shared,
    caps: &Caps,
) -> CodegenResult<String> {
    let names = crate::statics::static_names(program);
    emit_unit_within(program, target, optimized, unit, shared, caps, &names, None)
}

/// [`emit_unit_capped`] with the statics' names worked out once (`names`), and the module's
/// prologue from the externs `within` alone (those the unit refers to), not from all of the
/// program's: then the text says nothing about the rest of the program.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_unit_within(
    program: &vir::Program,
    target: &Target,
    optimized: bool,
    unit: &Unit,
    shared: &Shared,
    caps: &Caps,
    names: &crate::statics::StaticNames,
    within: Option<&BTreeSet<usize>>,
) -> CodegenResult<String> {
    let externs: Vec<&vir::ExternFn> = (program.externs.iter().enumerate())
        .filter(|(i, _)| within.is_none_or(|w| w.contains(i)))
        .map(|(_, e)| e)
        .collect();
    let mut out = String::new();
    let _ = writeln!(out, "; generated by velt_codegen_llvm");
    let _ = writeln!(out, "target triple = \"{}\"\n", target.triple);
    let own = unit.statics.iter().map(|&i| {
        let other_units = shared.statics.get(i).copied().unwrap_or(false);
        let how = if other_units {
            StaticDefinition::Shared
        } else if unit.ready {
            StaticDefinition::Common
        } else {
            StaticDefinition::Own
        };
        (i, how)
    });
    let imported = unit
        .static_imports
        .iter()
        .map(|&i| (i, StaticDefinition::Import));
    // In the order of their names, which don't depend on the program's other code (a static's
    // index does): a unit's module comes out the same whatever else the program adds.
    let mut statics: Vec<(usize, StaticDefinition)> = own.chain(imported).collect();
    statics.sort_by(|a, b| names.get(a.0).cmp(&names.get(b.0)));
    for (i, how) in statics {
        let s = program
            .statics
            .get(i)
            .ok_or_else(|| format!("ICE: unit uses unknown static #{i}"))?;
        out.push_str(&static_data(
            program,
            names,
            i,
            s,
            how,
            target.wide_pointer_slots(),
            target.os == crate::target::Os::Windows,
            target.os != crate::target::Os::Darwin,
        )?);
    }
    out.push('\n');
    let defines_main = unit_defines_main(program, unit);
    out.push_str(&match target.threads {
        true => crate::function::thread_blocks(program, defines_main),
        false => crate::function::tls_globals(&externs, defines_main, target.library),
    });
    let eh_definitions = crate::eh::definitions(&externs, target, personality_of(program, unit));
    out.push_str(&eh_definitions);
    for i in by_symbol(program, unit.declares.iter().copied()) {
        out.push_str(&told(
            program,
            shared.facts.get(i).and_then(Option::as_ref),
            i,
            &function_declaration(program, i)?,
        ));
    }

    let mut intrinsics = Intrinsics::default();
    let mut debug = DebugInfo::new(program, optimized);
    let mut bodies = String::new();
    let own = unit.defines.iter().map(|&i| {
        let other_units = shared.funcs.get(i).copied().unwrap_or(false);
        let how = if other_units {
            Definition::Shared
        } else {
            Definition::Own
        };
        (i, how)
    });
    let imported = unit.imports.iter().map(|&i| (i, Definition::Import));
    let program_features =
        crate::function::program_extension_features(&externs, crate::simd::Arch::of(target));
    let mut bodies_of: Vec<(usize, Definition)> = own.chain(imported).collect();
    let symbol = |i: usize| program.funcs.get(i).map(|f| f.symbol.as_str());
    bodies_of.sort_by(|a, b| symbol(a.0).cmp(&symbol(b.0)));
    let mut used = BTreeSet::new();
    for (i, how) in bodies_of {
        // One that was put away (`emit_objects_packing`) is taken out for as long as it is printed.
        let func = program
            .funcs
            .get(i)
            .ok_or_else(|| format!("ICE: unit defines unknown function #{i}"))?
            .whole();
        let func = &*func;
        used.extend(crate::units::Refs::of_function(func).externs);
        if caps.left_out == Some(i) {
            continue;
        }
        bodies.push('\n');
        let start = bodies.len();
        velt_vir::noting(
            &mut bodies,
            |bodies| {
                emit_function(
                    bodies,
                    (program, names),
                    (func, i),
                    how,
                    caps,
                    &mut intrinsics,
                    debug.as_mut(),
                    target,
                    program_features.as_deref(),
                )
            },
            |_| velt_vir::working_on("compiling", func),
        )
        .map_err(|e| format!("codegen: in function `{}`: {e}", func.symbol))?;
        if how != Definition::Import && shared.small.get(i) == Some(&true) {
            let facts = Facts::of_function("optsize", func.params.len());
            let text = told(program, Some(&facts), i, &bodies[start..]);
            bodies.truncate(start);
            bodies.push_str(&text);
        }
        if how == Definition::Import && shared.facts.get(i).is_some_and(Option::is_some) {
            let text = told(
                program,
                shared.facts.get(i).and_then(Option::as_ref),
                i,
                &bodies[start..],
            );
            bodies.truncate(start);
            bodies.push_str(&text);
        }
    }
    // A C function the program declares (`declare c`) may be one a helper declares too
    // (`memcmp`): one declaration of it.
    // The externs this module refers to: by its VIR, or by what the backend made of it (a math
    // operation's extern, called where the target has no instruction for it).
    unit_externs(program, unit, &[&out, &bodies], &mut used);
    out.push_str(&extern_declarations(program, &used)?);
    let externs: FxHashSet<String> = (used.iter())
        .filter_map(|&i| program.externs.get(i))
        .flat_map(|e| [global_name(&e.symbol), format!("@{}", e.symbol)])
        .collect();
    let stated = target.has_neon() && bodies.contains("\"target-features\"");
    // A module with start-up code (`vir::Function::baseline`): helpers stating no features get
    // the baseline's, a subset of every function's, so they inline into the start-up code too.
    let in_unit = |i: &usize| program.funcs.get(*i).is_some_and(|f| f.baseline);
    let has_baseline = unit.defines.iter().chain(&unit.imports).any(in_unit);
    let helper_features = match target.baseline_attributes().filter(|_| has_baseline) {
        Some(base) => Some(base),
        None if stated => Some(" \"target-features\"=\"+neon\""),
        None => None,
    };
    for decl in &intrinsics.declarations {
        // Or one the catch's definitions declare (`__C_specific_handler`, crate::eh).
        let declared = |n: &str| eh_definitions.lines().any(|l| declared_name(l) == Some(n));
        if declared_name(decl).is_some_and(|n| externs.contains(n) || declared(n)) {
            continue;
        }
        if decl == crate::simd::WORD {
            let coff = target.os == crate::target::Os::Windows;
            let _ = writeln!(out, "{}", crate::simd::word_definition(coff));
            continue;
        }
        let _ = writeln!(out, "{}", with_target_features(decl, helper_features));
    }
    out.push_str(&bodies);
    let _ = writeln!(
        out,
        "\nattributes {FN_ATTRS} = {{ {} }}",
        target.function_attributes().join(" ")
    );
    let mut stop = target.function_attributes();
    if !stop.contains(&"nounwind") {
        stop.push("nounwind");
    }
    let _ = writeln!(
        out,
        "attributes {STOP_UNWIND_ATTRS} = {{ {} }}",
        stop.join(" ")
    );
    let _ = writeln!(out, "attributes {EXTERN_ATTRS} = {{ \"velt-extern\" }}");
    let _ = writeln!(out, "attributes {NORETURN_ATTRS} = {{ noreturn }}");
    let _ = writeln!(
        out,
        "attributes {PURE_ATTRS} = {{ nounwind willreturn memory(none) }}"
    );
    let _ = writeln!(
        out,
        "attributes {READONLY_ATTRS} = {{ nounwind willreturn memory(read) }}"
    );
    for (kind, group) in ALLOCATOR_ATTRS {
        let _ = writeln!(out, "attributes {group} = {{ {} }}", kind.function_attrs());
    }
    out.push_str(&kept_wrappers(program, unit));
    if target.os == crate::target::Os::Darwin {
        out.push_str(&kept_exports(program, unit));
    }
    if let Some(entry) = wasm_entry(program, unit, target) {
        out.push_str(&entry);
    }
    if let Some(debug) = debug {
        out.push_str(&debug.finish(target));
    }
    if unit_writes_host_manifest(program, unit) {
        out.push_str(&host_manifest(program));
    }
    Ok(out)
}

/// On WebAssembly, the name the start of a module calls the program's `velt_main` by, in the unit
/// that defines it: wasi-libc's `_start` calls `__main_void` and exits with what it returns, and
/// the JS glue calls the export `velt_start`. A native program's entry object calls `velt_main`
/// itself (velt_codegen_cl `entry.rs`).
fn wasm_entry(program: &vir::Program, unit: &Unit, target: &Target) -> Option<String> {
    use crate::target::Os;
    let name = match target.os {
        Os::Wasi => "__main_void",
        Os::WasmBrowser => "velt_start",
        _ => return None,
    };
    let main = |f: &vir::Function| f.symbol == "velt_main" && f.linkage == Linkage::Export;
    let index = program.funcs.iter().position(main)?;
    unit.defines
        .contains(&index)
        .then(|| format!("@{name} = dso_local alias i32 (), ptr @\"velt_main\"\n"))
}

/// Whether `unit` defines the program's entry, `velt_main` (or, in a program without one, its
/// first function): exactly one unit does, and it defines the thread-local values too
/// (function/tls.rs), which the other units declare.
fn unit_defines_main(program: &vir::Program, unit: &Unit) -> bool {
    let main = program
        .funcs
        .iter()
        .position(|f| f.symbol == "velt_main")
        .unwrap_or(0);
    unit.defines.contains(&main) || program.funcs.is_empty()
}

/// Where `unit` gets the exceptions' personality ([`crate::eh::Personality`]): the unit that
/// defines `velt_main` defines it, the others declare it; an object that only imports
/// `velt_main` has a copy, unless the std cache serves it to release builds ([`Unit::served`]).
fn personality_of(program: &vir::Program, unit: &Unit) -> crate::eh::Personality {
    use crate::eh::Personality;
    let imported =
        (program.funcs.iter()).any(|f| f.symbol == "velt_main" && f.linkage == Linkage::Import);
    if imported && unit.served {
        Personality::Declare
    } else if imported {
        Personality::Copy
    } else if unit_defines_main(program, unit) {
        Personality::Define
    } else {
        Personality::Declare
    }
}

/// Does `unit` write the custom section of the host functions ([`host_manifest`])? The unit that
/// defines `velt_main`, or, in an object that only imports it (a prebuilt std object, velt_common
/// `std_hooks/prebuilt.rs`), the unit of its first function: the linker joins the object's lines
/// to the program's.
fn unit_writes_host_manifest(program: &vir::Program, unit: &Unit) -> bool {
    let imported =
        (program.funcs.iter()).any(|f| f.symbol == "velt_main" && f.linkage == Linkage::Import);
    let first = (program.funcs.iter()).position(|f| f.linkage != Linkage::Import);
    match imported {
        true => first.is_some_and(|i| unit.defines.contains(&i)),
        false => unit_defines_main(program, unit),
    }
}

/// `decl` (an intrinsic's declaration or a helper's definition) with `features`, explicit target
/// attributes, where it states none. Two cases, each a subset of every function's features so the
/// `alwaysinline` helper inlines into any of them:
/// - on arm64, NEON, in a module whose functions state features. A function of a program that
///   uses a CPU extension has explicit features (`function::extension_features`), and LLVM 23 does
///   not inline an `alwaysinline` helper without the attribute into a function with it
///   ("conflicting target features"; LLVM 21 did), which left every SIMD operation of such a
///   program a call. NEON is the arm64 baseline;
/// - in a module with start-up code (`vir::Function::baseline`), the baseline CPU's
///   (`Target::baseline_attributes`): a helper with the build CPU's features would not inline
///   into the start-up code, and its own code would use those features before the check.
fn with_target_features<'a>(decl: &'a str, features: Option<&str>) -> std::borrow::Cow<'a, str> {
    const PLAIN: &str = " alwaysinline nounwind {";
    let Some(features) = features else {
        return decl.into();
    };
    if !decl.starts_with("define ") || decl.contains("\"target-features\"") {
        return decl.into();
    }
    match decl.find(PLAIN) {
        Some(at) => format!(
            "{} alwaysinline nounwind{features} {{{}",
            &decl[..at],
            &decl[at + PLAIN.len()..]
        )
        .into(),
        None => decl.into(),
    }
}

/// One `declare` per distinct extern symbol not defined in this module, except the atomic
/// operations and WebAssembly's instructions, which are instructions (function/atomic.rs,
/// function/wasm.rs) with no function behind them.
/// Adds to `used`, the externs the bodies of `unit` refer to (its own and the ones copied in), those
/// of its statics (its own and the ones copied in), and any extern the module's text `emitted`
/// names (code the backend emits for an operation may call an extern, vir.rs invariant 12).
fn unit_externs(program: &vir::Program, unit: &Unit, emitted: &[&str], used: &mut BTreeSet<usize>) {
    let statics =
        (unit.statics.iter().chain(&unit.static_imports)).filter_map(|&i| program.statics.get(i));
    used.extend(statics.flat_map(|s| crate::units::Refs::of_static(s).externs));
    let named: FxHashSet<&str> = emitted.iter().flat_map(|text| global_names(text)).collect();
    for (i, e) in program.externs.iter().enumerate() {
        let quoted = global_name(&e.symbol);
        if named.contains(&quoted[1..]) || named.contains(e.symbol.as_str()) {
            used.insert(i);
        }
    }
}

/// The global names LLVM text `text` mentions, after their `@`: a quoted one with its quotes
/// (`"sym"`), a bare one as it is (`sym`).
fn global_names(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices('@').filter_map(move |(at, _)| {
        let rest = &text[at + 1..];
        let len = match rest.strip_prefix('"') {
            Some(q) => q.find('"')? + 2,
            None => rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$' | '-')))
                .unwrap_or(rest.len()),
        };
        (len > 0).then(|| &rest[..len])
    })
}

/// Function indices `funcs` in the order of their symbols, which don't depend on the program's
/// other code (an index does).
fn by_symbol(program: &vir::Program, funcs: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut out: Vec<usize> = funcs.collect();
    out.sort_by(|&a, &b| {
        let symbol = |i: usize| program.funcs.get(i).map(|f| f.symbol.as_str());
        symbol(a).cmp(&symbol(b))
    });
    out
}

/// The declarations of externs `used` (indices into `program.externs`), in the order of their
/// symbols: a unit declares the ones its code refers to, so an extern only other code calls
/// changes nothing in its module.
fn extern_declarations(program: &vir::Program, used: &BTreeSet<usize>) -> CodegenResult<String> {
    let defined: FxHashSet<&str> = program.funcs.iter().map(|f| f.symbol.as_str()).collect();
    let mut declared = FxHashSet::default();
    let mut out = String::new();
    let mut externs: Vec<&vir::ExternFn> = used
        .iter()
        .filter_map(|&i| program.externs.get(i))
        .collect();
    externs.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    for e in externs {
        if defined.contains(e.symbol.as_str())
            || !declared.insert(e.symbol.as_str())
            || velt_vir::atomic::AtomicCall::of_symbol(&e.symbol).is_some()
        {
            continue;
        }
        if velt_vir::tls::TlsCall::of_symbol(&e.symbol).is_some()
            || velt_vir::wasm::WasmCall::of_symbol(&e.symbol).is_some()
            || velt_vir::eh::is_backend_defined(&e.symbol)
        {
            continue;
        }
        let decl = match Allocator::of(&e.symbol, &e.params, e.ret) {
            Some(kind) => allocator_declaration(e, kind)?,
            None => plain_declaration(program, e)?,
        };
        out.push_str(&decl);
    }
    Ok(out)
}

/// `declare` line of a function another unit defines (with its parameter attributes, so calls
/// here are optimized as they would be in one module).
///
/// The function is linked into the same executable, so the declaration says so: without it LLVM
/// assumes the symbol may be preempted and calls it through the PLT and takes its address through
/// the GOT. An internal function shared between units is `hidden` in its unit, and is declared
/// `hidden` too. An exported one (`velt_main`) keeps default visibility, because the shared
/// runtime of debug builds looks it up by name (a hidden reference would hide the definition on
/// ELF), and is declared `dso_local` instead.
fn function_declaration(program: &vir::Program, index: usize) -> CodegenResult<String> {
    let func = program
        .funcs
        .get(index)
        .ok_or_else(|| format!("ICE: unit declares unknown function #{index}"))?;
    let linkage = match func.linkage {
        // Imported: defined `hidden` by the object the link adds (vir.rs invariant 11).
        Linkage::Internal | Linkage::Import => "hidden",
        Linkage::Export => "dso_local",
    };
    let params = parameters(func, false)?;
    Ok(format!(
        "declare {linkage} {}{} {}({params}) {FN_ATTRS}{}\n",
        allocator_return_attrs(func),
        abi_ret(func.ret)?,
        global_name(&func.symbol),
        allocator_group(func)
    ))
}

/// The allocator a function of the program is: velt_opt's wrappers of std's hooks
/// (`runtime::Allocator`), whose definitions and declarations carry its attributes.
pub(crate) fn function_allocator(func: &vir::Function) -> Option<Allocator> {
    Allocator::of(&func.symbol, &func.params, func.ret)
}

/// The attributes of the result of `func` when it is an allocator, before its type.
fn allocator_return_attrs(func: &vir::Function) -> &'static str {
    function_allocator(func).map_or("", Allocator::return_attrs)
}

/// The allocator attribute group of `func` (after its others, with a space), if it is one.
pub(crate) fn allocator_group(func: &vir::Function) -> String {
    let group = function_allocator(func)
        .and_then(|kind| ALLOCATOR_ATTRS.iter().find(|(k, _)| *k == kind))
        .map(|(_, g)| *g);
    group.map_or(String::new(), |g| format!(" {g}"))
}

/// `declare` line of an ordinary extern.
fn plain_declaration(program: &vir::Program, e: &vir::ExternFn) -> CodegenResult<String> {
    // A variadic call shape's extern (`vir::CAbi::fixed`) declares the function's fixed
    // parameters only.
    let declared = crate::c_struct::declared(e);
    let mut params = match &e.c_abi {
        // C structs by value (#2187 layer 3): `byval` and `sret` pointers (c_struct.rs).
        Some(_) => (e.params[..declared].iter().enumerate())
            .map(|(k, &t)| crate::c_struct::param(e, k, t))
            .collect::<CodegenResult<Vec<_>>>()
            .map(|ps| ps.join(", ")),
        None => signature_params(&e.params),
    }
    .map_err(|err| format!("codegen: extern `{}`: {err}", e.symbol))?;
    // A variadic C function: LLVM passes the further arguments with the target's variadic
    // convention (on the stack on Apple arm64, `%al` on x86-64, floats in integer registers on
    // Windows).
    if e.variadic {
        params.push_str(if declared == 0 { "..." } else { ", ..." });
    }
    let attrs = match (e.noreturn, runtime::effects(&e.symbol)) {
        (true, _) => NORETURN_ATTRS,
        (false, Effects::None) => PURE_ATTRS,
        (false, Effects::ReadOnly) => READONLY_ATTRS,
        // The cache of `charCodeAt`'s object is thread-local values the program defines, which
        // its own code may use too (velt_common `prebuilt::thread_shared`): no memory claim.
        (false, Effects::Any | Effects::ReadCaching) => EXTERN_ATTRS,
    };
    Ok(format!(
        "declare {} {}({params}) {attrs}{}\n",
        crate::c_struct::ret(program, e)?,
        global_name(&e.symbol),
        import_attrs(e)
    ))
}

/// The attributes that make a host function's declaration the WebAssembly import it is
/// (`vir::HostImport`); none for any other extern.
fn import_attrs(e: &vir::ExternFn) -> String {
    let Some(h) = &e.host else {
        return String::new();
    };
    format!(
        " \"wasm-import-module\"=\"{}\" \"wasm-import-name\"=\"{}\"",
        escape_bytes(h.module.as_bytes()),
        escape_bytes(h.name.as_bytes())
    )
}

/// The attribute that makes the program's own `@export` function an export of a module for a JS host,
/// which keeps it in the link; none for any other function.
pub(crate) fn module_export(func: &vir::Function, target: &Target) -> String {
    let exported =
        target.os == crate::target::Os::WasmBrowser && velt_vir::wasm::is_program_export(func);
    match exported {
        true => format!(" \"wasm-export-name\"=\"{}\"", func.symbol),
        false => String::new(),
    }
}

/// The metadata id of the custom section listing the host functions: far above the ids debug
/// info numbers from 0.
const HOST_MANIFEST_ID: u32 = 2_000_000_000;

/// The custom section listing the program's host functions (`vir::MANIFEST_SECTION`, one line
/// each), which the JS glue reads to convert their values; nothing without any.
fn host_manifest(program: &vir::Program) -> String {
    let lines: BTreeSet<String> = (program.externs.iter())
        .filter_map(|e| e.host.as_ref().map(vir::HostImport::manifest_line))
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let text: String = lines.into_iter().collect();
    format!(
        "!wasm.custom_sections = !{{!{HOST_MANIFEST_ID}}}\n!{HOST_MANIFEST_ID} = !{{!\"{}\", !\"{}\"}}\n",
        escape_bytes(vir::MANIFEST_SECTION.as_bytes()),
        escape_bytes(text.as_bytes())
    )
}

/// `declare` line of a runtime allocator function (see `runtime::Allocator`).
fn allocator_declaration(e: &vir::ExternFn, kind: Allocator) -> CodegenResult<String> {
    let mut params = Vec::with_capacity(e.params.len());
    for (i, &p) in e.params.iter().enumerate() {
        params.push(format!("{}{}", abi_type(p)?, kind.param_attrs(i, false)));
    }
    let group = ALLOCATOR_ATTRS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(EXTERN_ATTRS, |(_, g)| g);
    Ok(format!(
        "declare {}{} {}({}) {group}\n",
        kind.return_attrs(),
        abi_ret(e.ret)?,
        global_name(&e.symbol),
        params.join(", ")
    ))
}

/// Comma-separated parameter types (for declarations).
fn signature_params(params: &[vir::Ty]) -> CodegenResult<String> {
    let parts: CodegenResult<Vec<String>> = params.iter().map(|&p| abi_type(p)).collect();
    Ok(parts?.join(", "))
}

/// Parameter list of a definition: `%p<i>` names plus the VIR param attributes
/// (vir.rs invariant 9) as LLVM parameter attributes.
pub(crate) fn definition_params(func: &vir::Function) -> CodegenResult<String> {
    parameters(func, true)
}

/// Parameter types with their attributes, and `%p<i>` names when `named`. A function C calls
/// (`vir::Function::stops_unwind`) has no `signext`/`zeroext` on its small integer parameters:
/// C callers outside Darwin's arm64 ABI may leave their upper bits unset (AAPCS64), so it extends
/// them itself, as clang's definitions do there. Its result keeps its attribute.
fn parameters(func: &vir::Function, named: bool) -> CodegenResult<String> {
    let mut parts = Vec::with_capacity(func.params.len());
    let allocator = function_allocator(func);
    for (i, &p) in func.params.iter().enumerate() {
        let mut t = match func.stops_unwind {
            true => (llvm_type(p).map(str::to_string))
                .ok_or_else(|| format!("type {p:?} is not allowed in a signature"))?,
            false => abi_type(p)?,
        };
        if let Some(kind) = allocator {
            // Match veltc's debug_runtime(), including --release programs
            // built by a debug compiler. Declarations and definitions agree.
            let checked = cfg!(debug_assertions) && func.symbol == velt_vir::heap::REALLOC_WRAPPER;
            t.push_str(kind.param_attrs(i, checked));
        }
        let a = func.param_attr(i);
        if a.noalias {
            t.push_str(" noalias");
        }
        if a.readonly {
            t.push_str(" readonly");
        }
        if a.nonnull {
            t.push_str(" nonnull");
        }
        if a.dereferenceable > 0 {
            let _ = write!(t, " dereferenceable({})", a.dereferenceable);
        }
        if named {
            let _ = write!(t, " %p{i}");
        }
        parts.push(t);
    }
    Ok(parts.join(", "))
}

/// `define` line prefix for a function: linkage and return type. Functions shared between
/// units and imported copies are `hidden`: they never leave the executable.
pub(crate) fn define_prefix(func: &vir::Function, how: Definition) -> CodegenResult<String> {
    Ok(format!("{}{}", define_head(func, how)?, abi_ret(func.ret)?))
}

/// [`define_prefix`] up to the return type.
pub(crate) fn define_head(func: &vir::Function, how: Definition) -> CodegenResult<String> {
    let linkage = match (func.linkage, how) {
        // Defined in the executable being linked, so calls need no PLT/GOT indirection.
        (Linkage::Export, Definition::Own) if func.symbol.ends_with(crate::SHARED) => {
            "linkonce_odr hidden"
        }
        (Linkage::Export, Definition::Own | Definition::Shared) => "dso_local",
        (Linkage::Export, Definition::Import) => "available_externally dso_local",
        (Linkage::Internal, Definition::Own) => "internal",
        (Linkage::Internal, Definition::Shared) => "hidden",
        (Linkage::Internal, Definition::Import) => "available_externally hidden",
        (Linkage::Import, _) => {
            return Err(format!(
                "ICE: `{}` is imported (vir.rs invariant 11) but was planned as a definition",
                func.symbol
            ))
        }
    };
    Ok(format!("define {linkage} {}", allocator_return_attrs(func)))
}

/// The function a `declare` line declares (`@memcmp` of `declare i32 @memcmp(ptr, ...)`).
fn declared_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("declare ")?;
    let at = rest.find('@')?;
    let name = &rest[at..];
    Some(&name[..name.find('(')?])
}
