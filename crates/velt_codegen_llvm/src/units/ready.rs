//! std's functions ready compiled: of a small release program, each of std's functions whose code is,
//! after `velt_opt`, what the toolchain has an object of is linked from there, and clang compiles the
//! rest in one unit. What is small goes there as a body to inline (`available_externally`), what is
//! large as a declaration.
//!
//! An object is found by what clang would be given to make it: the function's own text and that of
//! every body beside it ([`near`]). So it is right wherever it is found, whatever the program is.

mod archive;
pub(crate) mod facts;

use std::collections::BTreeSet;

use velt_vir::vir;

use facts::Facts;

use super::{
    always_inline, assemble, copied_per_unit, is_executor, owners_by_content, owners_of_executor,
    side_of, GroupCount, Plan, References, Refs, Shared, Unit, EXECUTOR_APART, ONE_UNIT_BELOW, OWN,
};
use crate::inlining::Caps;
use crate::module::emit_unit_within;
use crate::target::{Os, Target};
use crate::{CodegenResult, ReadyFunctions};

/// A body of at most this weight stands beside an object's function, for LLVM to inline there.
const NEAR: usize = 200;
/// ...and beside the program's own code.
const NEAR_PROGRAM: usize = 130;
/// A function of at most this weight that only the program's own code calls, and from one place, stays in
/// its unit: LLVM inlines it there.
const ONCE: usize = 400;
/// The program has a copy of its own of what is at most of this weight and it calls with numbers. (Without
/// them bench/strings ran 3.5 % more instructions, whose texts have lengths it knows.)
const OWN_COPY: usize = 400;
/// What one function alone calls is compiled with it up to this weight.
const JOIN: usize = 4_000;

/// `object` and what LLVM found out about its function, as one value.
fn together(object: &[u8], facts: &Facts) -> Vec<u8> {
    let text = facts.to_text();
    let mut out = (text.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(object);
    out
}

/// What [`together`] put together.
fn apart(mut both: Vec<u8>) -> Option<(Vec<u8>, Facts)> {
    let len = u64::from_le_bytes(both.get(..8)?.try_into().ok()?);
    let end = (usize::try_from(len).ok()?.checked_add(8)).filter(|&n| n <= both.len())?;
    let object = both.split_off(end);
    let facts = Facts::of_text(std::str::from_utf8(&both[8..]).ok()?);
    Some((object, facts))
}

/// What the program's build takes ready and what is left for clang.
pub(crate) struct Ready {
    /// The objects: those of the functions that C and the runtime call, each by itself (a linker that
    /// reads its files once may be past an archive when it meets such a call), and the others' in one file.
    pub objects: Vec<Vec<u8>>,
    pub plan: Plan,
    pub caps: Caps,
}

/// What is known of the program's functions before any is looked for.
struct Functions<'a> {
    program: &'a vir::Program,
    target: &'a Target,
    refs: References,
    /// How many calls of it there are, the function of the last, and whether its address is taken.
    sites: Vec<usize>,
    caller: Vec<usize>,
    addressed: Vec<bool>,
    /// The function it is compiled with: itself, or the one of std's that alone calls it, from one place,
    /// where LLVM inlines it whatever its size, as in one module.
    root: Vec<usize>,
    /// Per root, what is compiled with it.
    members: Vec<Vec<usize>>,
    /// Whether its body may stand beside another's: not one whose callees are compiled with it alone.
    alone: Vec<bool>,
    /// Each candidate's text by itself, hashed.
    hashes: Vec<Option<[u8; 32]>>,
    caps: Caps,
    names: Vec<String>,
    shared: Shared,
}

impl Functions<'_> {
    fn of<'a>(program: &'a vir::Program, target: &'a Target) -> CodegenResult<Functions<'a>> {
        let refs = References::of(program);
        let n = program.funcs.len();
        let candidate: Vec<bool> = (program.funcs.iter())
            .map(|f| f.linkage != vir::Linkage::Import && of_std(&f.symbol))
            .collect();
        let (mut sites, mut caller, mut addressed) =
            (vec![0; n], vec![usize::MAX; n], vec![false; n]);
        for (f, r) in refs.funcs.iter().enumerate() {
            for (&g, &times) in &r.calls {
                (sites[g], caller[g]) = (sites[g] + times, f);
            }
        }
        for &g in (refs.funcs.iter().chain(&refs.statics)).flat_map(|r| &r.addresses) {
            addressed[g] = true;
        }
        let joins = |g: usize| {
            sites[g] == 1
                && !addressed[g]
                && candidate[g]
                && candidate[caller[g]]
                && program.funcs[g].inline != vir::Inline::Never
                && refs.weights[g] <= JOIN
        };
        // (Of a cycle that nothing else calls, each is its own.)
        let root: Vec<usize> = (0..n)
            .map(|g| {
                let up = std::iter::successors(Some(g), |&at| joins(at).then(|| caller[at]));
                up.take(n + 1)
                    .enumerate()
                    .last()
                    .map_or(g, |(k, at)| if k < n { at } else { g })
            })
            .collect();
        let mut members: Vec<Vec<usize>> = vec![vec![]; n];
        (0..n).for_each(|g| members[root[g]].push(g));
        let alone = (0..n)
            .map(|g| candidate[g] && members[g].len() == 1)
            .collect();
        // What a candidate refers to, itself or through a static, is seen from outside its unit.
        let mut shared = candidate.clone();
        let (_, named) = reached(&refs, (0..n).filter(|&f| candidate[f]));
        named.into_iter().for_each(|g| shared[g] = true);
        (0..n)
            .filter(|&g| root[g] != g)
            .for_each(|g| shared[g] = false);
        let mut functions = Functions {
            program,
            target,
            caps: Caps::of_units(program, &shared),
            names: crate::statics::static_names(program),
            shared: Shared {
                funcs: (shared.iter().zip(&program.funcs))
                    .map(|(s, f)| *s && f.linkage == vir::Linkage::Internal)
                    .collect(),
                statics: program
                    .statics
                    .iter()
                    .map(|s| !copied_per_unit(s))
                    .collect(),
                facts: vec![],
                small: program.funcs.iter().map(runs_rarely).collect(),
            },
            refs,
            sites,
            caller,
            addressed,
            root,
            members,
            alone,
            hashes: vec![],
        };
        let all: Vec<usize> = (0..n).collect();
        let hashes = crate::parallel(&all, cores(), |&f| {
            if !candidate[f] || functions.caps.left_out == Some(f) {
                return Ok(None);
            }
            let text = functions.print(vec![f], BTreeSet::new())?;
            Ok(Some(*blake3::hash(text.as_bytes()).as_bytes()))
        });
        functions.hashes = hashes.into_iter().collect::<Result<_, _>>()?;
        Ok(functions)
    }

    /// The module of the functions `defines` with the bodies `near` beside them. It says nothing of the
    /// rest of the program.
    fn print(&self, defines: Vec<usize>, near: BTreeSet<usize>) -> CodegenResult<String> {
        let refs = &self.refs;
        let unit = unit_of(self.program, refs, defines, near);
        let bodies = (unit.defines.iter().chain(&unit.imports)).map(|&g| &refs.funcs[g]);
        let statics = (unit.statics.iter().chain(&unit.static_imports)).map(|&s| &refs.statics[s]);
        let externs = (bodies.chain(statics))
            .flat_map(|r| r.externs.iter().copied())
            .collect();
        emit_unit_within(
            self.program,
            self.target,
            true,
            &unit,
            &self.shared,
            &self.caps,
            &self.names,
            Some(&externs),
        )
    }

    /// The bodies beside root `f`'s and its members'.
    fn near(&self, f: usize) -> BTreeSet<usize> {
        near(
            self.program,
            &self.refs,
            &self.alone,
            self.members[f].iter().copied(),
            NEAR,
        )
    }

    /// The object of root `f` and its members, from `store` or made for it, and what LLVM found out
    /// about `f`. (What it finds out about its callees isn't said to it: an object would be another for
    /// each program that lacks one of them.)
    fn object(
        &self,
        f: usize,
        store: &dyn ReadyFunctions,
    ) -> CodegenResult<Option<(Vec<u8>, Facts)>> {
        let (of, symbol) = (&self.members[f], &self.program.funcs[f].symbol);
        let near = self.near(f);
        // (In the order of their hashes: a program's own order is its own.)
        let mut texts: Vec<[u8; 32]> = (near.iter().chain(of))
            .filter_map(|&g| self.hashes[g])
            .collect();
        texts.sort_unstable();
        let target = self.target;
        let mut key = blake3::Hasher::new();
        key.update(b"velt ready function 1\0");
        for part in [
            crate::clang::opt_flag(),
            target.clang_triple().as_ref(),
            target.cpu_arg().as_deref().unwrap_or_default(),
            target.deployment_target_arg().unwrap_or_default(),
            symbol,
        ] {
            key.update(part.as_bytes());
            key.update(b"\0");
        }
        texts.iter().for_each(|t| {
            key.update(t);
        });
        let key = *key.finalize().as_bytes();
        if let Some(found) = store.get(&key).and_then(apart) {
            return Ok(Some(found));
        }
        if !store.makes() {
            return Ok(None);
        }
        let ir = self.print(of.clone(), near)?;
        let as_text = Target {
            to_ir: true,
            ..target.clone()
        };
        let (optimized, _) = crate::clang::compile_cached(ir.clone(), &as_text, true, None)?;
        let facts = Facts::of(&String::from_utf8_lossy(&optimized), symbol).unwrap_or_default();
        let (object, _) = crate::clang::compile_cached(ir, target, true, None)?;
        store.put(&key, &together(&object, &facts))?;
        Ok(Some((object, facts)))
    }

    /// Leaves out of `objects` what only the program's own code calls, from one place, and is small.
    fn leave_out(&self, objects: &mut [Option<Vec<u8>>]) {
        let calls: Vec<Vec<usize>> = self
            .refs
            .funcs
            .iter()
            .map(|r| r.calls.keys().copied().collect())
            .collect();
        let (comp, _) = super::components(&calls);
        // Callers first.
        let mut order: Vec<usize> = (0..objects.len()).collect();
        order.sort_by_key(|&f| std::cmp::Reverse(comp[f]));
        for f in order {
            let once = self.root[f] == f && self.sites[f] == 1 && !self.addressed[f];
            if once
                && objects[self.root[self.caller[f]]].is_none()
                && self.refs.weights[f] <= ONCE
                && self.program.funcs[f].inline != vir::Inline::Never
            {
                objects[f] = None;
            }
        }
    }

    /// Of the functions `is_ready` says, those the program's own code calls with numbers: it has copies of
    /// its own, which LLVM makes for the numbers it is given (a length it knows, a count that is never
    /// negative), as an object can't be made. The objects call the object's, and so does code of std that is
    /// compiled here: a second copy is for speed, and that code is rarely the program's hot one.
    fn own_copies(&self, is_ready: &[bool]) -> Vec<bool> {
        let mut own = vec![false; is_ready.len()];
        let rest = (self.refs.funcs.iter().zip(&self.program.funcs))
            .filter(|(_, f)| f.linkage != vir::Linkage::Import && !of_std(&f.symbol));
        for &g in rest.flat_map(|(r, _)| r.calls.keys()) {
            let (func, members) = (&self.program.funcs[g], &self.members[g]);
            if is_ready[g]
                && func.linkage == vir::Linkage::Internal
                && !func.cold
                && !func.rare
                && func.params.iter().any(|t| t.is_int())
                && members.iter().map(|&m| self.refs.weights[m]).sum::<usize>() <= OWN_COPY
                // (Two copies would have two addresses.)
                && members.iter().all(|&m| !self.addressed[m])
            {
                members.iter().for_each(|&m| own[m] = true);
            }
        }
        own
    }

    /// `VELT_STD_FUNCTIONS_SAY`: what is compiled here.
    fn say(&self, is_ready: &[bool]) {
        let mut left = 0;
        for ((f, func), &weight) in self
            .program
            .funcs
            .iter()
            .enumerate()
            .zip(&self.refs.weights)
        {
            if func.linkage != vir::Linkage::Import && !is_ready[f] {
                eprintln!("velt: std functions: not {} ({weight})", func.symbol);
                left += weight;
            }
        }
        eprintln!(
            "velt: std functions: {} of {} linked, {} statements, {left} left",
            is_ready.iter().filter(|r| **r).count(),
            is_ready.len(),
            self.refs.weights.iter().sum::<usize>() - left,
        );
    }
}

/// The plan of `program`'s build for `target` with what `store` has; `None` where it has nothing of it.
pub(crate) fn plan(
    program: &vir::Program,
    target: &Target,
    store: &dyn ReadyFunctions,
) -> CodegenResult<Option<Ready>> {
    let functions = Functions::of(program, target)?;
    let (refs, root) = (&functions.refs, &functions.root);
    let n = program.funcs.len();
    let roots: Vec<usize> = (0..n)
        .filter(|&f| root[f] == f)
        .filter(|&f| {
            functions.members[f]
                .iter()
                .all(|&g| functions.hashes[g].is_some())
        })
        .collect();
    let found = crate::parallel(&roots, cores(), |&f| functions.object(f, store));
    let (mut taken, mut facts) = (vec![None; n], vec![None; n]);
    for (&f, got) in roots.iter().zip(found) {
        if let Some((object, of)) = got? {
            (taken[f], facts[f]) = (Some(object), Some(of));
        }
    }
    functions.leave_out(&mut taken);
    let is_ready: Vec<bool> = root.iter().map(|&f| taken[f].is_some()).collect();
    if std::env::var_os("VELT_STD_FUNCTIONS_SAY").is_some() {
        functions.say(&is_ready);
    }
    if !is_ready.contains(&true) {
        return Ok(None);
    }
    // The rest in units as a program of its size. (Own copies in one unit alone: another would name the
    // object's by the same symbol.)
    let weight = |of: &dyn Fn(usize) -> bool| -> usize {
        ((0..n).filter(|&f| !is_ready[f] && of(f)))
            .map(|f| refs.weights[f])
            .sum()
    };
    let large = weight(&|_| true) >= ONE_UNIT_BELOW;
    let executor = weight(&|f| is_executor(&program.funcs[f].symbol)) >= EXECUTOR_APART;
    let own = match large || executor {
        true => vec![false; n],
        false => functions.own_copies(&is_ready),
    };
    let linked = Linked::of(&functions, &is_ready, &own);
    let mut left = References::of(program);
    for f in (0..n).filter(|&f| linked.functions[f]) {
        (left.funcs[f], left.weights[f]) = (Refs::default(), 0);
    }
    let (owner, split) = match (large, executor) {
        (true, _) => owners_by_content(program, &left, GroupCount::BySize),
        (false, true) => owners_of_executor(program, &left),
        (false, false) => (vec![0; n], vec![]),
    };
    let mut plan = assemble(program, refs, &owner, &split, Some(&linked));
    // (The first has the statics that only the objects name.)
    plan.units
        .retain(|u| !u.defines.is_empty() || !u.statics.is_empty());
    // A function an object defines is seen from outside; the program's own copy of it isn't.
    for (f, seen) in plan.shared.funcs.iter_mut().enumerate() {
        *seen = (*seen || linked.functions[f]) && !own[f];
    }
    let caps = Caps::of_units(program, &plan.shared.funcs);
    plan.shared.facts = facts;
    plan.shared.small = functions.shared.small;
    Ok(Some(Ready {
        objects: files(program, taken, target.os),
        plan,
        caps,
    }))
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// The files of `objects`, each of the function at its place.
fn files(program: &vir::Program, objects: Vec<Option<Vec<u8>>>, os: Os) -> Vec<Vec<u8>> {
    let (mut files, mut members) = (vec![], vec![]);
    for (func, object) in program.funcs.iter().zip(objects) {
        let Some(object) = object else { continue };
        if func.linkage == vir::Linkage::Export {
            files.push(object);
            continue;
        }
        let symbol = match os {
            Os::Darwin => format!("_{}", func.symbol),
            _ => func.symbol.clone(),
        };
        members.push(archive::Member { symbol, object });
    }
    files.push(archive::of(members, os));
    files
}

/// What the ready objects of a link are to the program's units.
pub(crate) struct Linked {
    /// Per function: an object defines it, and no unit does.
    pub functions: Vec<bool>,
    /// Per function: its body may stand beside a unit's.
    alone: Vec<bool>,
    /// Per function of the program's: an object names it.
    pub named: Vec<bool>,
    /// The statics the objects name.
    pub statics: BTreeSet<usize>,
}

impl Linked {
    /// Those of `functions` that `is_ready` says, but for the program's `own` copies.
    fn of(functions: &Functions, is_ready: &[bool], own: &[bool]) -> Linked {
        let program = functions.program;
        let (mut named, mut statics) = (vec![false; is_ready.len()], BTreeSet::new());
        for f in (0..is_ready.len()).filter(|&f| functions.root[f] == f && is_ready[f]) {
            let bodies = functions
                .near(f)
                .into_iter()
                .chain(functions.members[f].iter().copied());
            let (of_statics, funcs) = reached(&functions.refs, bodies);
            statics.extend(
                (of_statics.into_iter()).filter(|&s| !copied_per_unit(&program.statics[s])),
            );
            for g in funcs {
                named[g] |= !is_ready[g] && program.funcs[g].linkage == vir::Linkage::Internal;
            }
        }
        Linked {
            functions: is_ready.iter().zip(own).map(|(r, o)| *r && !o).collect(),
            alone: functions.alone.clone(),
            named,
            statics,
        }
    }

    /// The bodies of theirs that stand beside those of `of`.
    pub(super) fn beside(
        &self,
        program: &vir::Program,
        refs: &References,
        of: &[usize],
    ) -> BTreeSet<usize> {
        let among: Vec<bool> = (self.functions.iter().zip(&self.alone))
            .map(|(a, b)| *a && *b)
            .collect();
        near(program, refs, &among, of.iter().copied(), NEAR_PROGRAM)
    }
}

/// std's modules whose code runs once in a program, at its start or end, beside its tasks, or when someone
/// asks for a report.
const RARE: &[&str] = &[
    "P3cpuP5checkN",
    "P5hooksP3cpuN",
    "P10cpu__foundN",
    "P17cpu__limit__linuxN",
    "P12sched__debugN",
    "P14sched__monitorN",
    "P13sched__moduleN10dropAtExit",
    "P14sched__workersN5start",
    "P14sched__workersN12startWorkers",
    "P7processN10processEnv",
    "P12thread__nameN",
];

/// Is `func` code whose speed no program feels?
fn runs_rarely(func: &vir::Function) -> bool {
    of_std(&func.symbol)
        && (func.rare || func.cold || func.baseline || RARE.iter().any(|m| func.symbol.contains(m)))
}

/// Is `symbol` std's, or glue that names no other module's code? (Glue for a program's own closures and
/// classes has its text from that program.)
fn of_std(symbol: &str) -> bool {
    let named = |at: usize| {
        let rest = &symbol[at + 2..];
        !rest.starts_with(|c: char| c.is_ascii_digit())
            || rest.starts_with("3std")
            || rest.starts_with("15_3cgenerated_3eP3std")
    };
    side_of(symbol) != OWN
        && !symbol.starts_with(super::MODULE_STATE_PREFIX)
        && symbol.match_indices("_V").all(|(at, _)| named(at))
}

/// The bodies that stand beside `of`'s: what they call, and what those call in turn, each at most
/// `limit` in weight, or marked `@inline`, and one of `among`.
fn near(
    program: &vir::Program,
    refs: &References,
    among: &[bool],
    of: impl IntoIterator<Item = usize>,
    limit: usize,
) -> BTreeSet<usize> {
    let of: BTreeSet<usize> = of.into_iter().collect();
    let mut out = BTreeSet::new();
    let mut pending: Vec<usize> = of.iter().copied().collect();
    while let Some(f) = pending.pop() {
        for &g in refs.funcs[f].calls.keys() {
            let small = refs.weights[g] <= limit || always_inline(program, g);
            let fits = small && among[g] && program.funcs[g].inline != vir::Inline::Never;
            if fits && !of.contains(&g) && out.insert(g) {
                pending.push(g);
            }
        }
    }
    out
}

/// The statics `of` refers to, directly or through others, and the functions they and those do.
fn reached(
    refs: &References,
    of: impl IntoIterator<Item = usize>,
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let mut statics = BTreeSet::new();
    let mut funcs = BTreeSet::new();
    let mut pending = vec![];
    for f in of {
        pending.extend(refs.funcs[f].statics.iter().copied());
        funcs.extend(refs.funcs[f].funcs());
    }
    while let Some(s) = pending.pop() {
        if statics.insert(s) {
            pending.extend(refs.statics[s].statics.iter().copied());
            funcs.extend(refs.statics[s].funcs());
        }
    }
    (statics, funcs)
}

/// The unit that defines `defines` with the bodies `imports` beside them.
fn unit_of(
    program: &vir::Program,
    refs: &References,
    defines: Vec<usize>,
    imports: BTreeSet<usize>,
) -> Unit {
    let bodies: BTreeSet<usize> = defines
        .iter()
        .copied()
        .chain(imports.iter().copied())
        .collect();
    let (statics, funcs) = reached(refs, bodies.iter().copied());
    let (own, other) = statics
        .into_iter()
        .partition(|&s| copied_per_unit(&program.statics[s]));
    Unit {
        declares: funcs.difference(&bodies).copied().collect(),
        defines,
        imports: imports.into_iter().collect(),
        statics: own,
        static_imports: other,
        served: false,
        ready: true,
    }
}
