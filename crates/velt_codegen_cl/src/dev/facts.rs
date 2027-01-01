//! What `velt dev` remembers about a program version to compare the next one with: per function
//! key its signature, fingerprint and the pinned functions it refers to; the layouts live data
//! may have; which keys live data may hold as code addresses; `main`'s keys; and what the
//! module state looks like.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{
    AggId, AggLayout, Callee, Const, Function, Operand, Place, Program, Proj, Rvalue, StaticData,
    StaticId, Stmt, Terminator, Ty,
};

use super::left::{Layouts, Tables};
use super::{roles, rounds};
mod read;

pub(crate) use read::Read;
pub use read::{reader, FunctionRead};

use velt_vir::fingerprint::{
    fingerprint, has_entry, hooks_as_entries, is_state_layout, Canon, Fingerprint, Mode,
};

/// Facts about one function of a version.
#[derive(Clone, PartialEq)]
pub(crate) struct FunctionFacts {
    /// Its index in the program.
    pub index: usize,
    /// Parameter and return types (scalars only, VIR invariant 2).
    pub signature: Signature,
    pub fingerprint: Fingerprint,
    /// The same with a call of a std hook spelled alike through its function and through its entry in
    /// the hook library (`Canon::function_hooks_as_entries`): what tells whether it makes the
    /// values it made before.
    pub makes: Fingerprint,
    /// Of a closure: the print of its code without its own number, which another closure of the
    /// function has whose place it takes.
    pub unnumbered: Option<Fingerprint>,
    /// Keys of the pinned functions it calls or takes the address of.
    pub pinned_refs: Vec<String>,
    /// Keys of the functions whose address it takes.
    pub address_refs: Vec<String>,
    /// What it calls by name in a loop ([`super::rounds`]).
    pub called_again: Box<[u64]>,
}

/// Facts about a whole version.
#[derive(Clone, PartialEq)]
pub(crate) struct Facts {
    /// By function key (symbol).
    pub funcs: FxHashMap<String, FunctionFacts>,
    /// Per layout name: its structural spellings, each with its field count (state machines
    /// excluded: pinned). Generic types have one spelling per instance.
    pub layouts: FxHashMap<String, FxHashMap<String, usize>>,
    /// Keys whose address is taken (function values, closures, vtable slots): live data may
    /// still call them after an edit.
    pub address_taken: FxHashSet<String>,
    /// The functions nothing reaches ([`unused`]). A version whose functions but a few are another
    /// one's keeps those an edit leaves without a use, which a cold build doesn't have.
    pub unused: FxHashSet<String>,
    /// `velt_main` and the user `main` functions it starts (already running, never re-run).
    pub main: FxHashSet<String>,
    /// The code of each, a call of a std hook spelled the same through its function or its entry in
    /// the hook library (`Canon::function_hooks_as_entries`): a version that takes the library
    /// calls the same hooks there, which leaves what `main` did as it was.
    pub main_code: FxHashMap<String, Fingerprint>,
    /// The program's module state, if it has any.
    pub module_state: Option<ModuleState>,
    /// The read-only statics whose address code may compare (a type's table), by contents, with
    /// their index: those that no other static of the program equals.
    pub tables: FxHashMap<Fingerprint, usize>,
    /// The contents that more than one such static has.
    pub repeated: FxHashSet<Fingerprint>,
    /// The tables of each type, by contents: those that point at glue made for the type (what
    /// drops or prints a value of it), under its name in the glue's symbols.
    pub type_tables: FxHashMap<String, FxHashSet<Fingerprint>>,
    /// The closures of this version, by their names in the source, that the one compared with it may
    /// lack: those made before keep their code ([`super::DevSession::may_leave`]). None but while the
    /// two are compared.
    pub leaving: Vec<String>,
}

/// The module state of a version (module-level `let`s, velt_vir lower/module_state.rs): one
/// block the runtime keys by the address of the program's descriptor (`ModuleDesc`).
#[derive(Clone, PartialEq)]
pub(crate) struct ModuleState {
    /// The descriptor's index in the program's statics.
    pub desc: StaticId,
    /// The descriptor by contents (size, alignment, slot names, which functions initialize and
    /// drop the block) and the fingerprints of those functions, which spell the block's layout
    /// and the initializers, a std hook's call the same through its function or its entry in
    /// the hook library (`Canon::function_hooks_as_entries`): two versions with the same key can
    /// share one block. The initializers are functions each (`velt_vir::SLOT_INIT`), which the
    /// one of the whole block only calls: they are not in the key ([`super::refresh`]).
    pub key: Vec<Fingerprint>,
    /// Keys of the functions that reach the block (pass the descriptor to the runtime: a slot's
    /// address, or the whole block's).
    pub users: Vec<String>,
    /// The block's layout (its aggregate's structural spelling) and how many slots it has; `None` if no code
    /// reads or writes one.
    pub layout: Option<(String, usize)>,
    /// What [`ModuleState::takes`] asks.
    block: Block,
}

/// A version's block of module state, for a version after it.
#[derive(Clone, Default, PartialEq)]
struct Block {
    /// Its size, with room at its end, and alignment.
    room: Vec<u8>,
    /// Its places, each as what stands there.
    places: Vec<String>,
    /// The name of each slot, by its key.
    names: std::collections::BTreeMap<u32, Vec<u8>>,
    /// A worker may have a copy of it, which stays as it is.
    copied: bool,
}

impl ModuleState {
    /// May a worker have a copy of it? The copies stay as they are, and are read by the version they were made for.
    pub fn copied(&self) -> bool {
        self.block.copied
    }

    /// The names of its slots, in the order of initialization.
    pub fn names(&self) -> impl PartialEq + '_ {
        self.block.names.values().collect::<Vec<_>>()
    }

    /// Can a version whose module state is `next` go on with the block of this one, though other slots are in it:
    /// some at the end, or fewer? Gives those that are new, whose initializers have to run.
    pub fn takes(&self, next: &ModuleState) -> Option<Vec<u32>> {
        let (old, new) = (&self.block, &next.block);
        let same = |(key, name): (&u32, &Vec<u8>)| old.names.get(key).is_none_or(|n| n == name);
        let fits = old.room == new.room
            && !old.room.is_empty()
            && !(old.copied || new.copied)
            && new.places.starts_with(&old.places)
            && new.names.iter().all(same);
        let more = new.names.keys().filter(|k| !old.names.contains_key(k));
        (fits && old.names != new.names).then(|| more.copied().collect())
    }
}

impl Facts {
    /// The facts of `program`, a version whose functions other than `changed` are those of the
    /// version whose facts are `prev` (`velt dev`'s spliced versions): theirs are taken from
    /// `prev` (when their keys are still theirs), the program-wide ones gathered again.
    pub(crate) fn update(prev: &Facts, program: &Program, changed: &[usize]) -> Facts {
        let canon = Canon::new(program, Mode::HotReload);
        let (tables, repeated) = tables(program, &canon);
        let mut facts = Facts {
            funcs: FxHashMap::default(),
            layouts: layouts(program, &canon),
            address_taken: FxHashSet::default(),
            unused: unused(program),
            main: prev.main.clone(),
            main_code: FxHashMap::default(),
            module_state: None,
            tables,
            repeated,
            type_tables: FxHashMap::default(),
            leaving: vec![],
        };
        for data in &program.statics {
            for (_, target) in &data.relocs {
                if let Const::Func(f) = target {
                    facts.address_taken.insert(symbol(program, f.0));
                }
            }
        }
        let pinned = PinnedStatics::of_some();
        let mut redo = vec![false; program.funcs.len()];
        changed.iter().for_each(|&i| redo[i] = true);
        for (i, func) in program.funcs.iter().enumerate() {
            let kept = (prev.funcs.get(&func.symbol)).filter(|_| !redo[i]);
            let fn_facts = match kept {
                Some(f) => FunctionFacts {
                    index: i,
                    ..f.clone()
                },
                None => {
                    let (f, main) = function_facts(program, &canon, &pinned, i, &func.whole());
                    if func.symbol == "velt_main" {
                        facts.main = main;
                    }
                    f
                }
            };
            facts.funcs.insert(func.symbol.clone(), fn_facts);
        }
        facts
            .address_taken
            .extend(facts.funcs.values().flat_map(|f| f.address_refs.clone()));
        facts.main_code = main_code(program, &canon, &facts);
        let passed = crate::bodies::each(&program.funcs, |f| state_passed(&f.whole()));
        facts.module_state = module_state(program, &canon, passed);
        let desc = facts.module_state.as_ref().map(|m| m.desc);
        facts.type_tables = type_tables(program, &canon, desc);
        facts
    }
}

impl Facts {
    /// Notes `layout`, the program's aggregate `id`, one more than there were.
    pub(crate) fn add_layout(&mut self, canon: &Canon, id: AggId, layout: &AggLayout) {
        add_layout(&mut self.layouts, canon, id, layout);
    }

    /// Notes the program's static `id`, one more than there were.
    pub(crate) fn add_static(&mut self, program: &Program, canon: &Canon, id: StaticId) {
        let s = &program.statics[id.0 as usize];
        let mut tables = (
            std::mem::take(&mut self.tables),
            std::mem::take(&mut self.repeated),
        );
        add_table(&mut tables, canon, id, s);
        (self.tables, self.repeated) = tables;
        if let Some(name) = table_type(program, s) {
            let prints = self.type_tables.entry(name.to_string()).or_default();
            prints.insert(canon.static_fingerprint(id));
        }
    }
}

/// How a function is called: its params, each pointer with the size of what it leads to, and what it returns.
///
/// A text, an object and whatever may be an error come back where a pointer says, and the machine's signature is then
/// the same for all. The size tells whether the function may throw: such a result has a tag of its own in front, so it
/// is always larger than the same one without. Two *types* of one size are told apart by name, before this is asked
/// (velt_vir `boxing/shapes.rs`), for methods and closures too.
///
/// An async function gives back a promise, whose result whoever holds it reads where the function's step wrote it: so the
/// form of that result counts as well ([`result_form`]).
pub(super) type Signature = (Vec<(Ty, u64)>, Ty, u64);

fn signature(program: &Program, func: &Function, refs: &[(u32, bool)]) -> Signature {
    // (The frame of an async function's step has another size after almost every edit. A step is only given frames
    // of its own version: `roles::is_pinned`.)
    let size = |i: usize| match func.is_poll {
        true => 0,
        false => (func.param_attrs.get(i)).map_or(0, |a| a.dereferenceable),
    };
    let params = func.params.iter().enumerate();
    let params = params.map(|(i, &ty)| (ty, size(i))).collect();
    let steps = refs.iter().map(|&(f, _)| &program.funcs[f as usize]);
    let step = steps
        .into_iter()
        .find(|f| roles::is_step_of(&f.symbol, &func.symbol));
    (
        params,
        func.ret,
        step.map_or(0, |f| result_form(program, &f.whole())),
    )
}

/// The form of the result of the async function whose step is `step`: how many bytes it has for it, and whether it writes
/// one that may be an error. Its state begins with the result, and the word that says where it goes on comes next, which
/// is the state's first field. That word starts at a multiple of four, so the bytes alone don't tell a value of 15 from
/// the same with a tag in front.
fn result_form(program: &Program, step: &Function) -> u64 {
    let state = deref_agg(step).and_then(|a| program.aggs[a.0 as usize].fields.first());
    let tagged = |a: AggId| program.aggs[a.0 as usize].name.starts_with(RESULT);
    let throws = deref_agg_of(step, &tagged).is_some();
    state.map_or(0, |&(_, at)| u64::from(at)) << 1 | u64::from(throws)
}

/// What the layouts of a value that may be an error are called (velt_vir `type_name`).
const RESULT: &str = "Result<";

/// The layouts and the types' tables `program` has from these on ([`Facts::layouts`], [`Facts::type_tables`]).
pub(super) fn added(
    program: &Program,
    canon: &Canon,
    aggs: usize,
    statics: usize,
) -> (Layouts, Tables) {
    let (mut layouts, mut tables) = (Layouts::default(), Tables::default());
    for (i, layout) in program.aggs.iter().enumerate().skip(aggs) {
        add_layout(&mut layouts, canon, AggId(i as u32), layout);
    }
    for (i, s) in program.statics.iter().enumerate().skip(statics) {
        if let Some(name) = table_type(program, s) {
            let prints = tables.entry(name.to_string()).or_default();
            prints.insert(canon.static_fingerprint(StaticId(i as u32)));
        }
    }
    (layouts, tables)
}

/// The functions whose bodies are out at once where they are gone through one after the other.
const AT_A_TIME: usize = 1024;

/// [`Facts::main_code`], once `facts` has the functions and `main`.
fn main_code(program: &Program, canon: &Canon, facts: &Facts) -> FxHashMap<String, Fingerprint> {
    (facts.main.iter())
        .filter_map(|k| {
            let func = program.funcs.get(facts.funcs.get(k)?.index)?;
            Some((k.clone(), canon.function_hooks_as_entries(&func.whole())))
        })
        .collect()
}

/// The facts of `func`, the program's function `index`, and for `velt_main` the keys of `main`.
pub(crate) fn function_facts(
    program: &Program,
    canon: &Canon,
    pinned: &PinnedStatics,
    index: usize,
    func: &Function,
) -> (FunctionFacts, FxHashSet<String>) {
    let refs = references(func);
    let mut address_refs: Vec<String> = (refs.iter())
        .filter(|(_, address)| *address)
        .map(|&(f, _)| symbol(program, f))
        .collect();
    address_refs.sort();
    address_refs.dedup();
    let direct = refs.iter().map(|&(f, _)| f);
    let mut pinned_refs: Vec<String> = direct
        .chain(pinned.of(program, func))
        .map(|f| symbol(program, f))
        .filter(|s| roles::is_pinned(s))
        .collect();
    pinned_refs.sort();
    pinned_refs.dedup();
    let main = match func.symbol == "velt_main" {
        true => main_keys(program, &refs),
        false => FxHashSet::default(),
    };
    let text = canon.text(func);
    let unnumbered = roles::closure_code(&func.symbol)
        .map(|closure| unnumbered(program, canon, func, &text, closure));
    let print = fingerprint(&text);
    let calls_hook = refs
        .iter()
        .any(|&(f, _)| has_entry(&program.funcs[f as usize].symbol));
    let fn_facts = FunctionFacts {
        index,
        signature: signature(program, func, &refs),
        fingerprint: print,
        makes: match calls_hook {
            true => hooks_as_entries(&text),
            false => print,
        },
        unnumbered,
        pinned_refs,
        address_refs,
        called_again: rounds::called_again(program, func),
    };
    (fn_facts, main)
}

/// [`FunctionFacts::unnumbered`] of `func`, the code of `closure`, whose canonical text is `text`: the
/// closure's name, which has its number, is in its symbol and in the name of what it captures, or of
/// its state.
fn unnumbered(
    program: &Program,
    canon: &Canon,
    func: &Function,
    text: &str,
    closure: &str,
) -> Fingerprint {
    let name = roles::display(closure);
    let mut own = text.replace(closure, "itself").replace(&name, "itself");
    // Its layouts are those of every instance, named without the type arguments.
    let plain = roles::closure_name(closure);
    let captured = deref_agg(func).filter(|a| {
        let layout = program.aggs[a.0 as usize].name.strip_prefix(&plain);
        matches!(layout, Some(" env" | " state"))
    });
    if let Some(a) = captured {
        let printed = format!("#{:x}", fingerprint(canon.agg(a)));
        own = own.replace(&printed, "captured");
    }
    fingerprint(&own)
}

/// The functions of `program` that no exported one reaches by calls and addresses, nor a static
/// (velt_opt `dead_funcs`, whose rule this is). A static no code uses any more counts too, as an
/// earlier version's data may point at it.
pub(crate) fn unused(program: &Program) -> FxHashSet<String> {
    let refs = crate::bodies::each(&program.funcs, |f| references(&f.whole()));
    unused_by(program, |i: usize| refs[i].iter().map(|&(to, _)| to))
}

/// [`unused`], where `refs` says what a function calls or takes the address of: whoever has that
/// needn't read the code of a whole program for it.
pub(super) fn unused_by<R: IntoIterator<Item = u32>>(
    program: &Program,
    refs: impl Fn(usize) -> R,
) -> FxHashSet<String> {
    let funcs = &program.funcs;
    let mut live: Vec<bool> = (funcs.iter())
        .map(|f| f.linkage == velt_vir::vir::Linkage::Export)
        .collect();
    for (_, target) in program.statics.iter().flat_map(|s| &s.relocs) {
        if let Const::Func(f) = target {
            live[f.0 as usize] = true;
        }
    }
    let mut work: Vec<usize> = (0..funcs.len()).filter(|&i| live[i]).collect();
    while let Some(i) = work.pop() {
        for to in refs(i) {
            if !std::mem::replace(&mut live[to as usize], true) {
                work.push(to as usize);
            }
        }
    }
    let left = funcs.iter().zip(live).filter(|(_, live)| !live);
    left.map(|(f, _)| f.symbol.clone()).collect()
}

/// Per layout name its structural spellings ([`Facts::layouts`]).
fn layouts(program: &Program, canon: &Canon) -> FxHashMap<String, FxHashMap<String, usize>> {
    let mut out: FxHashMap<String, FxHashMap<String, usize>> = FxHashMap::default();
    for (i, layout) in program.aggs.iter().enumerate() {
        add_layout(&mut out, canon, AggId(i as u32), layout);
    }
    out
}

fn add_layout(
    layouts: &mut FxHashMap<String, FxHashMap<String, usize>>,
    canon: &Canon,
    id: AggId,
    layout: &AggLayout,
) {
    if !is_state_layout(&layout.name) {
        let spellings = layouts.entry(layout.name.clone()).or_default();
        spellings.insert(canon.agg(id).to_string(), layout.fields.len());
    }
}

/// [`Facts::tables`] and [`Facts::repeated`] of `program`.
fn tables(
    program: &Program,
    canon: &Canon,
) -> (FxHashMap<Fingerprint, usize>, FxHashSet<Fingerprint>) {
    let mut out = Default::default();
    for (i, s) in program.statics.iter().enumerate() {
        add_table(&mut out, canon, StaticId(i as u32), s);
    }
    out
}

/// Notes static `id`, `s`, in the [`tables`] so far, if its address may be compared.
fn add_table(
    (tables, repeated): &mut (FxHashMap<Fingerprint, usize>, FxHashSet<Fingerprint>),
    canon: &Canon,
    id: StaticId,
    s: &StaticData,
) {
    if s.address_free || s.mutable.is_some() || s.symbol.is_some() {
        return;
    }
    let print = canon.static_fingerprint(id);
    if repeated.contains(&print) {
        return;
    }
    if tables.insert(print, id.0 as usize).is_some() {
        tables.remove(&print);
        repeated.insert(print);
    }
}

/// [`Facts::type_tables`] of `program`, whose module state's descriptor `desc` is no type's table.
fn type_tables(
    program: &Program,
    canon: &Canon,
    desc: Option<StaticId>,
) -> FxHashMap<String, FxHashSet<Fingerprint>> {
    let mut out: FxHashMap<String, FxHashSet<Fingerprint>> = FxHashMap::default();
    let desc = desc.map(|d| d.0 as usize);
    for (i, s) in (program.statics.iter().enumerate()).filter(|(i, _)| Some(*i) != desc) {
        if let Some(name) = table_type(program, s) {
            let print = canon.static_fingerprint(StaticId(i as u32));
            out.entry(name.to_string()).or_default().insert(print);
        }
    }
    out
}

/// The type that static `s` is a table of ([`Facts::type_tables`]). (The list of what the cycle
/// collector looks through names the glue of many, and no value points at it.)
fn table_type<'p>(program: &'p Program, s: &StaticData) -> Option<&'p str> {
    if s.address_free {
        return None;
    }
    s.relocs.iter().find_map(|(_, target)| match target {
        Const::Func(f) => {
            let glue = program.funcs.get(f.0 as usize)?;
            roles::glue_type(&glue.symbol)
        }
        _ => None,
    })
}

/// The module state of `program`: its descriptor is the static every function reaching the
/// block passes to `velt_module_state`, or on a native target to std's hooks instead (the
/// executor in Velt's `schedModuleState` and `schedModuleBlock`, module_blocks.velt's
/// `moduleState` and `moduleBlock` without it), which take it cast to a `usize`.
/// `passed`: the descriptor each function passes ([`state_passed`]).
fn module_state(
    program: &Program,
    canon: &Canon,
    passed: Vec<Option<StaticId>>,
) -> Option<ModuleState> {
    let mut desc = None;
    let mut users = vec![];
    for (func, passed) in program.funcs.iter().zip(passed) {
        if let Some(s) = passed {
            desc = Some(s);
            users.push(func.symbol.clone());
        }
    }
    let desc = desc?;
    let data = program.statics.get(desc.0 as usize)?;
    let mut key = vec![canon.static_fingerprint(desc)];
    // An initializer that calls a std hook makes the same values whether the hook's module is
    // compiled into the program or in `velt dev`'s hook library, which a reload may move it into.
    for (_, target) in &data.relocs {
        if let Const::Func(f) = target {
            let f = program.funcs.get(f.0 as usize);
            key.extend(f.map(|f| canon.function_hooks_as_entries(&f.whole())));
        }
    }
    users.sort();
    // The block's own aggregate: of several, those of the versions before, the last. And its slots: a name each,
    // NUL-terminated (the word at offset 32), and the key of each (at offset 56).
    let state_agg =
        (program.aggs.iter().enumerate().rev()).find(|(_, l)| l.name == velt_vir::STATE_AGG_NAME);
    let table = |offset: u32| {
        let found = data.relocs.iter().find_map(|(at, t)| match t {
            Const::Static(s) if *at == offset => program.statics.get(s.0 as usize),
            _ => None,
        });
        found.map_or(&[][..], |s| &s.bytes)
    };
    let names = table(32).split(|&b| b == 0).map(<[u8]>::to_vec);
    let slots = table(32).iter().filter(|&&b| b == 0).count();
    let keys = (table(56).as_chunks::<8>().0.iter()).map(|k| u64::from_le_bytes(*k) as u32);
    let layout = state_agg.map(|(i, _)| (canon.agg(AggId(i as u32)).to_string(), slots));
    let place = |(ty, offset): &(Ty, u32)| match ty {
        Ty::Agg(a) => format!("{}@{offset}", canon.agg(*a)),
        ty => format!("{ty:?}@{offset}"),
    };
    let block = Block {
        room: data.bytes.get(..16).unwrap_or_default().to_vec(),
        places: state_agg.map_or(vec![], |(_, l)| l.fields.iter().map(place).collect()),
        names: keys.zip(names).collect(),
        copied: program
            .funcs
            .iter()
            .any(|f| f.symbol == velt_vir::MODULE_COPY),
    };
    Some(ModuleState {
        desc,
        key,
        users,
        layout,
        block,
    })
}

/// The descriptor that `func` reaches the module state's block by, if it is one of the functions that do
/// ([`velt_vir::MODULE_ACCESS`]): the static that it gives first to what it calls. That may be one of several hooks
/// of std, in the program or in a library, so none is named here: one left out would make the program count as one
/// without module state, whose values a save never makes again.
pub(crate) fn state_passed(func: &Function) -> Option<StaticId> {
    if !velt_vir::MODULE_ACCESS.contains(&func.symbol.as_str()) {
        return None;
    }
    func.blocks.iter().find_map(|b| match &b.term {
        Terminator::Call { args, .. } => match args.first()? {
            Operand::Const(Const::Static(s), _) => Some(*s),
            arg => cast_static(func, arg),
        },
        _ => None,
    })
}

/// The static `arg` holds when it is a local `func` assigns a static's address cast to an
/// integer (`desc as usize`, how module state passes its descriptor to the std hooks).
fn cast_static(func: &Function, arg: &Operand) -> Option<StaticId> {
    let Operand::Copy(p) = arg else {
        return None;
    };
    func.blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .find_map(|s| match s {
            Stmt::Assign(to, Rvalue::Cast(Operand::Const(Const::Static(s), _), _)) if to == p => {
                Some(*s)
            }
            _ => None,
        })
}

/// The aggregate `func` reads or writes its first parameter (the block) as.
fn deref_agg(func: &Function) -> Option<AggId> {
    deref_agg_of(func, &|_| true)
}

/// [`deref_agg`], the first that `wanted` takes.
fn deref_agg_of(func: &Function, wanted: &dyn Fn(AggId) -> bool) -> Option<AggId> {
    let of = |p: &Place| match p.proj.first() {
        Some(Proj::Deref(Ty::Agg(a))) if p.local.0 == 0 && wanted(*a) => Some(*a),
        _ => None,
    };
    let operand = |o: &Operand| match o {
        Operand::Copy(p) => of(p),
        Operand::Const(..) => None,
    };
    for block in &func.blocks {
        for stmt in &block.stmts {
            let found = match stmt {
                Stmt::Assign(lhs, rv) => of(lhs).or_else(|| match rv {
                    Rvalue::AddrOf(p) => of(p),
                    _ => stmt_operands(stmt).into_iter().find_map(operand),
                }),
                _ => stmt_operands(stmt).into_iter().find_map(operand),
            };
            if found.is_some() {
                return found;
            }
        }
        if let Terminator::Call { args, dest, .. } = &block.term {
            if let Some(a) = args
                .iter()
                .find_map(operand)
                .or_else(|| dest.as_ref().and_then(of))
            {
                return Some(a);
            }
        }
    }
    None
}

fn symbol(program: &Program, f: u32) -> String {
    program
        .funcs
        .get(f as usize)
        .map_or_else(String::new, |f| f.symbol.clone())
}

/// `velt_main` plus the user functions it calls or starts (not glue), a synchronous `main` through
/// the root of its task (`_Gsync_main_root`). Where a script declares `main` and starts it itself
/// (`main();`, as in Node), the function `velt_main` starts is the script's statements, and `main`
/// counts too: it isn't called again either.
fn main_keys(program: &Program, refs: &[(u32, bool)]) -> FxHashSet<String> {
    let mut keys = user_functions(program, refs);
    keys.insert("velt_main".to_string());
    let root = (refs.iter())
        .filter_map(|&(f, _)| program.funcs.get(f as usize))
        .find(|f| f.symbol == "_Gsync_main_root");
    if let Some(root) = root {
        keys.extend(user_functions(program, &references(&root.whole())));
    }
    let script = velt_vir::mangle::script_main();
    let main = velt_vir::mangle::mangle("main");
    let starts = |f: &Function| {
        state_of(&f.symbol) == script
            && (user_functions(program, &references(&f.whole())).iter())
                .any(|k| state_of(k) == main)
    };
    if keys.iter().any(|k| state_of(k) == script) && program.funcs.iter().any(starts) {
        // An asynchronous one by its poll function alone: its entry holds the size of its state,
        // which changes with that of a function it awaits in a loop.
        let poll = format!("{main}$poll");
        let is_async = program.funcs.iter().any(|f| f.symbol == poll);
        keys.insert(if is_async { poll } else { main });
    }
    keys
}

/// The functions `refs` names that are no glue.
fn user_functions(program: &Program, refs: &[(u32, bool)]) -> FxHashSet<String> {
    (refs.iter())
        .map(|&(f, _)| symbol(program, f))
        .filter(|s| !s.starts_with("_G"))
        .collect()
}

/// The async function whose state machine `key` is part of, or `key`.
fn state_of(key: &str) -> &str {
    key.split('$').next().unwrap_or(key)
}

/// Finds the pinned functions that code reaches through the read-only data it names: a generator's
/// object points at a table of them, which is the constructor's only way to its `$poll`.
pub(crate) struct PinnedStatics {
    /// The statics that reach one; `None`: not looked for, for a few functions.
    reaching: Option<FxHashSet<u32>>,
}

impl PinnedStatics {
    /// For every function of `program`.
    pub fn of_all(program: &Program) -> PinnedStatics {
        let mut users: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut work = vec![];
        for (i, s) in program.statics.iter().enumerate() {
            for (_, target) in &s.relocs {
                match target {
                    Const::Func(f) if is_pinned_at(program, f.0) => work.push(i as u32),
                    Const::Static(t) => users.entry(t.0).or_default().push(i as u32),
                    _ => {}
                }
            }
        }
        let mut reaching = FxHashSet::default();
        while let Some(s) = work.pop() {
            if reaching.insert(s) {
                work.extend(users.get(&s).into_iter().flatten());
            }
        }
        PinnedStatics {
            reaching: Some(reaching),
        }
    }

    /// For a few functions.
    pub fn of_some() -> PinnedStatics {
        PinnedStatics { reaching: None }
    }

    /// The pinned functions reached through the statics `func` names.
    fn of(&self, program: &Program, func: &Function) -> Vec<u32> {
        let mut work = static_references(func);
        let (mut seen, mut found) = (FxHashSet::default(), vec![]);
        while let Some(s) = work.pop() {
            let leads = self.reaching.as_ref().is_none_or(|r| r.contains(&s));
            if !leads || !seen.insert(s) {
                continue;
            }
            let data = program.statics.get(s as usize);
            for (_, target) in data.into_iter().flat_map(|d| &d.relocs) {
                match target {
                    Const::Func(f) if is_pinned_at(program, f.0) => found.push(f.0),
                    Const::Static(t) => work.push(t.0),
                    _ => {}
                }
            }
        }
        found
    }
}

fn is_pinned_at(program: &Program, f: u32) -> bool {
    (program.funcs.get(f as usize)).is_some_and(|f| roles::is_pinned(&f.symbol))
}

/// Functions `func` refers to: (VIR function index, whether as an address rather than a call).
pub(crate) fn references(func: &Function) -> Vec<(u32, bool)> {
    let mut out = vec![];
    constants(func, &mut |c, address| {
        if let Const::Func(f) = c {
            out.push((f.0, address));
        }
    });
    out
}

/// The statics `func` names.
pub(super) fn static_references(func: &Function) -> Vec<u32> {
    let mut out = vec![];
    constants(func, &mut |c, _| {
        if let Const::Static(s) = c {
            out.push(s.0);
        }
    });
    out
}

/// Calls `visit` with every constant of `func`'s code, and whether it is a value rather than what
/// a call calls.
fn constants(func: &Function, visit: &mut impl FnMut(&Const, bool)) {
    let operand = |op: &velt_vir::vir::Operand, visit: &mut dyn FnMut(&Const, bool)| {
        if let velt_vir::vir::Operand::Const(c, _) = op {
            visit(c, true);
        }
    };
    for block in &func.blocks {
        for stmt in &block.stmts {
            for op in stmt_operands(stmt) {
                operand(op, visit);
            }
        }
        match &block.term {
            Terminator::Call { callee, args, .. } => {
                match callee {
                    Callee::Func(f) => visit(&Const::Func(*f), false),
                    Callee::Ptr(through) => operand(&through.target, visit),
                    Callee::Extern(_) => {}
                }
                args.iter().for_each(|a| operand(a, visit));
            }
            Terminator::Branch { cond: op, .. }
            | Terminator::Switch { value: op, .. }
            | Terminator::Return(op) => operand(op, visit),
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

/// The operands a statement reads.
fn stmt_operands(stmt: &Stmt) -> Vec<&velt_vir::vir::Operand> {
    match stmt {
        Stmt::Assign(_, rv) => match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => vec![a],
            Rvalue::Binary(_, a, b) => vec![a, b],
            Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => ops.iter().collect(),
            Rvalue::AddrOf(_) => vec![],
        },
        Stmt::MemCopy { dst, src, .. } => vec![dst, src],
        Stmt::MemCopyDyn { dst, src, len, .. } => vec![dst, src, len],
        Stmt::MemSet { dst, byte, len } => vec![dst, byte, len],
        Stmt::Nop => vec![],
    }
}
