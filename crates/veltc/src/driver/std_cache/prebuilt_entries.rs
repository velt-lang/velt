//! The entries of the executor's native object beside its hooks (velt_common
//! `std_hooks/prebuilt.rs` "Entries", #5249): std's plain functions.

use std::collections::{HashMap, HashSet};

use velt_common::std_hooks::prebuilt;
use velt_vir::vir::{self, Callee, Const, Linkage, Operand, Terminator};

pub(in crate::driver::std_cache) use velt_vir::ENTRY_PREFIX as PREFIX;

impl super::Finder {
    /// Does the executor's object define the plain function of std named `name`
    /// (`velt_sema::entries`), and does it take its callers' sites? Natively only.
    pub(crate) fn entry(&self, name: &str) -> Option<bool> {
        let wasm = velt_codegen_llvm::is_wasm(&self.target);
        let (first, _) = prebuilt::of_module(prebuilt::EXECUTOR).next()?;
        if wasm || !self.linked(first) {
            return None;
        }
        // The objects it calls, which the link adds with it.
        let theirs = prebuilt::calls_objects(prebuilt::EXECUTOR, wasm);
        let there =
            |o: &&'static str| (prebuilt::of_module(o).next()).is_some_and(|(i, _)| self.linked(i));
        if !theirs.iter().all(there) {
            return None;
        }
        let symbols = self.entries.get_or_init(|| {
            let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            let found = seen.get(prebuilt::EXECUTOR).and_then(|f| f.as_ref());
            found.map_or_else(Default::default, |f| {
                (f.entries.iter())
                    .filter_map(|l| l.split(' ').next()?.strip_prefix(PREFIX))
                    .map(str::to_string)
                    .collect()
            })
        });
        let own = velt_vir::mangle::mangle(name);
        match symbols.contains(&format!("{own}_LA")) {
            true => Some(true),
            false => symbols.contains(&own).then_some(false),
        }
    }

    /// The facts of a program the executor's object notes, once [`Finder::entry`] found it.
    pub(crate) fn entry_facts(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let found = seen.get(prebuilt::EXECUTOR).and_then(|f| f.as_ref());
        (found.iter())
            .flat_map(|f| f.entries.iter().filter_map(|l| l.strip_prefix(FACT)))
            .map(str::to_string)
            .collect()
    }
}

/// The facts of a program the entries' code reads that other code notes: on in the world, whose
/// code then takes the general path, right for any program. And those its code notes that hold for
/// it alone: it reads the `cause` of its own errors (`errorCause`), and no error crosses an entry. Taken for
/// the program's, that one kept the causes of every program with a promise, and with them std's code
/// for values held as `any`.
pub(in crate::driver::std_cache) const FACTS: &[&str] = &[
    "Date",
    "anyBigint",
    "askedSymbol",
    "catchesPanics",
    "datePrimitive",
    "errorCause",
    "foreignLoop",
    "isolates",
    "nodeTimers",
    "reactorTls",
    "recordAccessors",
    "recordFrozen",
    "stringTag",
    "thrownValue",
    "watchedClosures",
];

/// `Err` where the world's code reads (`read`) a fact its code doesn't note (`noted`): the object
/// would leave out the path of the programs that do.
pub(in crate::driver::std_cache) fn facts_are_on(
    noted: &[(String, String)],
    read: &[String],
) -> Result<(), String> {
    let off = (read.iter()).find(|r| {
        !noted.iter().any(|(_, n)| n == *r)
            && !prebuilt::TESTS_ONLY.contains(&r.as_str())
            && *r != prebuilt::LIBRARY
    });
    match off {
        Some(fact) => Err(format!(
            "its code reads `stdUsed({fact:?})`, which is off in it: add it to `FACTS`"
        )),
        None => Ok(()),
    }
}

/// What the world's root has beside its hooks: the imports of every module with entries, and a
/// catch of panics, so that a panic in the object, or one it raises for the program, unwinds in a
/// program that catches them (in any other nothing catches, and it ends the process).
pub(in crate::driver::std_cache) fn imports() -> String {
    let modules = (prebuilt::ENTRY_MODULES.iter().enumerate()).map(|(i, m)| {
        let path = m.trim_start_matches("std/");
        format!("import * as e{i} from \"./{path}\";\n")
    });
    let catch = "import { catchPanic } from \"velt/task\";\n\nasync function catches(): Promise<void> {\n  await catchPanic(async () => {});\n}\n";
    modules.chain([catch.to_string()]).collect()
}

/// What a function names: functions it calls or takes the address of, externs and statics.
#[derive(Default)]
struct Names {
    funcs: Vec<usize>,
    /// Of those, the ones it takes the address of.
    addresses: Vec<usize>,
    externs: Vec<usize>,
    statics: Vec<usize>,
}

fn names_of(program: &vir::Program, f: &vir::Function) -> Names {
    let mut n = Names::default();
    let mut statics = vec![];
    let take = |c: &Const, statics: &mut Vec<usize>, n: &mut Names| match c {
        Const::Func(g) => {
            n.funcs.push(g.0 as usize);
            n.addresses.push(g.0 as usize);
        }
        Const::Extern(e) => n.externs.push(e.0 as usize),
        Const::Static(s) => statics.push(s.0 as usize),
        _ => {}
    };
    super::super::select::visit(f, &mut |op| {
        if let Operand::Const(c, _) = op {
            take(c, &mut statics, &mut n);
        }
    });
    for b in &f.blocks {
        if let Terminator::Call { callee, .. } = &b.term {
            match callee {
                Callee::Func(g) => n.funcs.push(g.0 as usize),
                Callee::Extern(e) => n.externs.push(e.0 as usize),
                _ => {}
            }
        }
    }
    let mut seen = HashSet::new();
    while let Some(s) = statics.pop() {
        if seen.insert(s) {
            n.statics.push(s);
            for (_, c) in &program.statics[s].relocs {
                take(c, &mut statics, &mut n);
            }
        }
    }
    n
}

/// The facts of `noted` (with the function that notes each) which the object notes: those of the
/// functions its exports reach. The world has more, whose code no program that links the object runs:
/// a fact of theirs would only make each such program compile what it switches on.
pub(in crate::driver::std_cache) fn noted_in<'n>(
    program: &vir::Program,
    noted: &'n [(String, String)],
) -> Vec<&'n str> {
    let exported = |(_, f): &(usize, &vir::Function)| f.linkage == Linkage::Export;
    let mut todo: Vec<usize> = (program.funcs.iter().enumerate())
        .filter(exported)
        .map(|(i, _)| i)
        .collect();
    let mut reached = HashSet::new();
    while let Some(i) = todo.pop() {
        if reached.insert(i) {
            todo.extend(names_of(program, &program.funcs[i]).funcs);
        }
    }
    let symbols: Vec<&str> = (reached.iter())
        .map(|&i| program.funcs[i].symbol.as_str())
        .collect();
    let stays = |name: &str| {
        let own = velt_vir::mangle::mangle(name);
        symbols.iter().any(|s| is_of(s, &own))
    };
    let mut out: Vec<&str> = (noted.iter())
        .filter(|(by, _)| stays(by))
        .map(|(_, fact)| fact.as_str())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Is `symbol` that of the function whose symbol is `own`, of an instance of it or of a part of its
/// code (`_LA`, `$poll`), also as an entry?
fn is_of(symbol: &str, own: &str) -> bool {
    let symbol = symbol.strip_prefix(PREFIX).unwrap_or(symbol);
    (symbol.strip_prefix(own)).is_some_and(|rest| rest.is_empty() || rest.starts_with(['_', '$']))
}

/// The functions of `program`, the world of `hir`, that can be entries: each one's index, its
/// symbol, and whether it is the one its callers' sites are passed to.
pub(in crate::driver::std_cache) fn roots(
    program: &vir::Program,
    hir: &velt_sema::hir::Program,
) -> Vec<(usize, String)> {
    let by_symbol: HashMap<&str, usize> = (program.funcs.iter().enumerate())
        .map(|(i, f)| (f.symbol.as_str(), i))
        .collect();
    (0..hir.defs.len() as u32)
        .map(velt_sema::hir::DefId)
        .filter(|&d| velt_sema::entries::is_entry(hir, d))
        .filter_map(|d| match &hir.defs[d.0 as usize] {
            velt_sema::hir::Def::Fn(f) => Some(velt_vir::mangle::mangle(&f.name)),
            _ => None,
        })
        .flat_map(|s| [format!("{s}_LA"), s])
        .filter_map(|s| Some((*by_symbol.get(s.as_str())?, format!("{PREFIX}{s}"))))
        .collect()
}

/// Export the functions `roots` of `program` under their symbols: their `entry` lines. A function
/// whose code reaches state only the program can keep is no entry (`words`: the names of the
/// words that hold no reference), and one that is a hook's too keeps that symbol: its entry is a
/// function that calls it.
pub(in crate::driver::std_cache) fn export(
    program: &mut vir::Program,
    roots: Vec<(usize, String)>,
    (addressed, symbolic, laid_out): (&[String], &[String], &[String]),
    words: &HashMap<u64, String>,
) -> Result<Vec<String>, String> {
    // The release of the references static atomics hold (velt_vir `static_atomic.rs`), named by a
    // table only `velt_main` hands on, which the object has none of.
    let release = (program.funcs.iter()).position(|f| f.symbol == "_Gstatics_drop");
    if let Some(at) = release {
        let its = |c: &Const| matches!(c, Const::Func(f) if f.0 as usize == at);
        for s in &mut program.statics {
            s.relocs.retain(|(_, c)| !its(c));
        }
        program.funcs[at].blocks.clear();
        program.funcs[at].locals.clear();
        program.funcs[at].linkage = Linkage::Import;
    }
    let named: Vec<Names> = program.funcs.iter().map(|f| names_of(program, f)).collect();
    // The functions std takes the address of that are no entries: the program may have a copy of
    // its own, whose address differs. (An instance of a generic one is named after it.)
    let entries: HashSet<usize> = roots.iter().map(|(i, _)| *i).collect();
    let addressed: Vec<String> = (addressed.iter())
        .map(|n| velt_vir::mangle::mangle(n))
        .collect();
    let symbolic: HashSet<String> = (symbolic.iter())
        .map(|n| velt_vir::mangle::mangle(n))
        .collect();
    let laid_out: HashSet<String> = (laid_out.iter())
        .map(|n| velt_vir::mangle::mangle(n))
        .collect();
    let two_copies = |g: usize| {
        let symbol = &program.funcs[g].symbol;
        !entries.contains(&g) && (addressed.iter()).any(|a| is_of(symbol, a))
    };
    // Why a function's own code can't be in the object: state only the program can keep, or what
    // lowering has to see in the program's own code to lower the rest of it by.
    let own = |(f, n): (&vir::Function, &Names)| -> Option<String> {
        // A program that catches panics is lowered as one (its frames drop what they own when a
        // panic unwinds) because its own code has the catch.
        let mut externs = n.externs.iter().map(|&e| &program.externs[e].symbol);
        if let Some(s) = externs.find(|s| s.starts_with("velt_module_") || velt_vir::eh::is_try(s))
        {
            return Some(s.clone());
        }
        // An async function's code: the program runs on the executor.
        if f.symbol.ends_with("$poll") {
            return Some(format!("`{}`", f.symbol));
        }
        let own = f.symbol.strip_suffix("_LA").unwrap_or(&f.symbol);
        if symbolic.contains(own) {
            return Some(format!("a symbol in `{own}`"));
        }
        if laid_out.contains(own) {
            return Some(format!("an object the program lays out in `{own}`"));
        }
        if let Some(&g) = n.addresses.iter().find(|&&g| two_copies(g)) {
            return Some(format!("the address of `{}`", program.funcs[g].symbol));
        }
        let mut ids = n.statics.iter().filter_map(|&s| program.statics[s].mutable);
        ids.find(|id| !words.contains_key(id))
            .map(|_| "a word holding a reference".to_string())
    };
    let mut why: Vec<Option<String>> = program.funcs.iter().zip(&named).map(own).collect();
    // Spread to the callers.
    let mut callers = vec![vec![]; named.len()];
    for (i, n) in named.iter().enumerate() {
        n.funcs.iter().for_each(|&g| callers[g].push(i));
    }
    let mut todo: Vec<usize> = (0..why.len()).filter(|&i| why[i].is_some()).collect();
    while let Some(i) = todo.pop() {
        for &c in &callers[i] {
            if why[c].is_none() {
                why[c] = why[i].clone();
                todo.push(c);
            }
        }
    }
    // Nor can a hook's: then there is no object, and programs compile the executor.
    for (f, w) in program.funcs.iter().zip(&why) {
        if let (Linkage::Export, Some(w)) = (f.linkage, w) {
            return Err(format!("the hook `{}` reaches {w}", f.symbol));
        }
    }
    let mut out = vec![];
    for (i, symbol) in roots {
        if let Some(w) = &why[i] {
            if super::super::stats() {
                crate::style::line(format_args!(
                    "velt: prebuilt hooks: `{symbol}` is no entry: it reaches {w}"
                ));
            }
            continue;
        }
        let at = match program.funcs[i].linkage {
            Linkage::Export => forward(program, i),
            _ => i,
        };
        let f = &mut program.funcs[at];
        f.symbol = symbol;
        f.linkage = Linkage::Export;
        super::super::prebuilt_object::unknown_callers(f);
        out.push(super::entry_line(&f.symbol, &f.params, f.ret));
    }
    Ok(out)
}

/// A function that calls function `to` with its own arguments, for a second symbol of it.
fn forward(program: &mut vir::Program, to: usize) -> usize {
    use velt_vir::vir::{BasicBlock, BlockId, Local, LocalDecl, Place};
    let (params, ret) = (program.funcs[to].params.clone(), program.funcs[to].ret);
    let mut f = vir::Function::new(String::new(), params.clone(), ret, Linkage::Internal);
    let args = (0..params.len() as u32)
        .map(|i| Operand::Copy(Place::local(Local(i))))
        .collect();
    let unit = ret == vir::Ty::Unit;
    let result = Local(f.locals.len() as u32);
    if !unit {
        f.locals.push(LocalDecl::new(ret, None));
    }
    let value = || match unit {
        true => Operand::Const(Const::Unit, vir::Ty::Unit),
        false => Operand::Copy(Place::local(result)),
    };
    f.blocks = vec![
        BasicBlock {
            stmts: vec![],
            term: Terminator::Call {
                callee: Callee::Func(vir::FuncId(to as u32)),
                args,
                dest: (!unit).then(|| Place::local(result)),
                next: BlockId(1),
                unwind: None,
            },
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Return(value()),
        },
    ];
    program.funcs.push(f);
    program.funcs.len() - 1
}

/// What the symbol of a word of state starts with, before its id (`vir::StaticData::mutable`).
const WORD: &str = "velt_word_";

/// The symbol of the word of state `id` where objects of one link share it.
pub(in crate::driver::std_cache) fn word_symbol(id: u64) -> String {
    format!("{WORD}{id:016x}")
}

/// Is `s` a word of state the program defines ([`import_words`])?
pub(in crate::driver::std_cache) fn is_word(s: &vir::StaticData) -> bool {
    s.linkage == Linkage::Import && s.symbol.as_deref().is_some_and(|s| s.starts_with(WORD))
}

/// Make each static atomic of std's in `program` (the names of those holding no reference:
/// `words`) the word of the program that links the object: imported under a symbol made of its
/// id, so the object and the program's own code of the same module share one word.
pub(in crate::driver::std_cache) fn import_words(
    program: &mut vir::Program,
    words: &HashMap<u64, String>,
) {
    for s in &mut program.statics {
        let Some(id) = s.mutable.filter(|id| words.contains_key(id)) else {
            continue;
        };
        if s.linkage == Linkage::Internal {
            s.symbol = Some(word_symbol(id));
            s.linkage = Linkage::Import;
        }
    }
}

/// The words the code of `program` reaches, as `static` lines name them: symbol, size and the
/// starting value's bytes.
pub(in crate::driver::std_cache) fn words(program: &vir::Program) -> Vec<String> {
    let mut reached = HashSet::new();
    for f in program.funcs.iter().filter(|f| !f.blocks.is_empty()) {
        reached.extend(names_of(program, f).statics);
    }
    let mut out: Vec<String> = (reached.into_iter())
        .map(|s| &program.statics[s])
        .filter(|s| is_word(s))
        .filter_map(|s| {
            let bytes: String = s.bytes.iter().map(|b| format!("{b:02x}")).collect();
            Some(format!("{} {bytes}", s.symbol.as_deref()?))
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Is `line` a `static` line of a word ([`words`])?
pub(in crate::driver::std_cache) fn word_of(line: &str) -> Option<(&str, u64, Vec<u8>)> {
    let (symbol, bytes) = line.split_once(' ')?;
    let id = u64::from_str_radix(symbol.strip_prefix(WORD)?, 16).ok()?;
    let bytes: Option<Vec<u8>> = (0..bytes.len() / 2)
        .map(|i| u8::from_str_radix(bytes.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect();
    let bytes = bytes.filter(|b| matches!(b.len(), 1 | 2 | 4 | 8))?;
    Some((symbol, id, bytes))
}

/// What an `entry` line of a fact its code notes starts with ([`super::Finder::entry_facts`]).
pub(in crate::driver::std_cache) const FACT: &str = "fact:";
