//! The module state of a version: its block, by the descriptor that says what is in it.

use velt_vir::fingerprint::{Canon, Fingerprint};
use velt_vir::vir::{
    AggId, Const, Function, Operand, Program, Rvalue, StaticData, StaticId, Stmt, Terminator, Ty,
};

/// How the names begin of the functions a module state's descriptor names: its initializers, its drop and its copy.
const OF_MODULE: &str = "_Gmodule_";

/// Is `s` the descriptor of a module state? A program that was kept over saves has those of the versions before in
/// it too, which are as little the table of a type as the one in use.
pub(super) fn is_descriptor(program: &Program, s: &StaticData) -> bool {
    s.relocs.iter().any(|(_, target)| match target {
        Const::Func(f) => {
            (program.funcs.get(f.0 as usize)).is_some_and(|f| f.symbol.starts_with(OF_MODULE))
        }
        _ => false,
    })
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

/// The module state of `program`: its descriptor is the static every function reaching the
/// block passes to `velt_module_state`, or on a native target to std's hooks instead (the
/// executor in Velt's `schedModuleState` and `schedModuleBlock`, module_blocks.velt's
/// `moduleState` and `moduleBlock` without it), which take it cast to a `usize`.
/// `passed`: the descriptor each function passes ([`state_passed`]).
pub(super) fn module_state(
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

#[cfg(test)]
mod tests {
    use velt_vir::fingerprint::Mode;
    use velt_vir::vir::{FuncId, Terminator};

    use super::*;
    use crate::tests::FuncBuilder;

    /// A kept program has the descriptors of the versions before among its statics: none is a type's table, which an
    /// edit would change.
    #[test]
    fn a_descriptor_of_any_version_is_no_types_table() {
        let func = |name: &str| {
            let mut fb = FuncBuilder::internal(name, &[], Ty::Unit);
            let b = fb.block();
            fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)));
            fb.finish()
        };
        let names = ["_Gmodule_init", "_Gmodule_drop", "_Gdyndrop_5Point"];
        let of = |at: u32, f: u32, size: u8| StaticData {
            bytes: vec![size; 48],
            relocs: vec![(at, Const::Func(FuncId(f)))],
            ..Default::default()
        };
        let program = Program {
            funcs: names.map(func).into(),
            statics: vec![of(16, 0, 1), of(24, 1, 2), of(0, 2, 3), of(16, 0, 4)],
            ..Default::default()
        };
        let canon = Canon::new(&program, Mode::HotReload);
        let tables = super::super::type_tables(&program, &canon, Some(StaticId(3)));
        assert_eq!(tables.keys().collect::<Vec<_>>(), ["5Point"]);
    }
}
