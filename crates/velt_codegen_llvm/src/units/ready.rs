//! std's functions ready compiled: of a small release program, each of std's functions whose code is,
//! after `velt_opt`, what the toolchain has an object of is linked from there, and clang compiles the
//! rest in one unit. What is small goes there as a body to inline (`available_externally`), what is
//! large as a declaration.
//!
//! An object is found by what clang would be given to make it: the function's own text and that of
//! every body beside it ([`near`]). So it is right wherever it is found, whatever the program is.

mod archive;

use std::collections::BTreeSet;

use velt_vir::vir;

use super::{
    always_inline, assemble, copied_per_unit, is_executor, owners_by_content, owners_of_executor,
    side_of, GroupCount, Plan, References, Refs, Shared, Unit, ONE_UNIT_BELOW, OWN,
};
use crate::inlining::Caps;
use crate::module::emit_unit_within;
use crate::target::{Os, Target};
use crate::{CodegenResult, ReadyFunctions};

/// A body of at most this weight stands beside an object's function and beside the program's, for LLVM to
/// inline there: as [`super::SPLIT_IMPORT_WEIGHT`], and for its reason (with 130 beside the program's,
/// `between` stayed a call and bench/stdport/to_fixed ran 27 % more instructions).
const NEAR: usize = 400;
/// A function below this weight that code compiled here calls, or has the address of, is compiled here too.
/// It saves clang little, and as an object it costs its callers: LLVM can't make it for what they give it
/// (bench/strings ran 3.5 % more instructions, whose texts have lengths it knows; records/spread_rest 1.2 %).
const SMALL: usize = 400;
/// The scheduler, where a program has units of its own for it, has them for what is left of it from this weight
/// on.
const EXECUTOR_LEFT: usize = 4_000;
/// What one function alone calls is compiled with it up to this weight.
const JOIN: usize = 4_000;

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
                small: program.funcs.iter().map(runs_rarely).collect(),
            },
            refs,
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

    /// The object of root `f` and its members, from `store` or made for it.
    fn object(&self, f: usize, store: &dyn ReadyFunctions) -> CodegenResult<Option<Vec<u8>>> {
        let (of, symbol) = (&self.members[f], &self.program.funcs[f].symbol);
        let near = self.near(f);
        // (In the order of their hashes: a program's own order is its own.)
        let mut texts: Vec<[u8; 32]> = (near.iter().chain(of))
            .filter_map(|&g| self.hashes[g])
            .collect();
        texts.sort_unstable();
        let target = self.target;
        let mut key = compiled_for(target);
        key.update(symbol.as_bytes());
        key.update(b"\0");
        texts.iter().for_each(|t| {
            key.update(t);
        });
        let key = *key.finalize().as_bytes();
        if let Some(found) = store.get(&key) {
            return Ok(Some(found));
        }
        if !store.makes() {
            return Ok(None);
        }
        let ir = self.print(of.clone(), near)?;
        let (object, _) = crate::clang::compile_cached(ir, target, true, None)?;
        store.put(&key, &object)?;
        Ok(Some(object))
    }

    /// How much is compiled with root `f`, itself included.
    fn weight(&self, f: usize) -> usize {
        self.members[f].iter().map(|&m| self.refs.weights[m]).sum()
    }

    /// Leaves out of `objects` what the program runs faster with compiled here: small functions at the edge
    /// of the code that is ([`SMALL`]), and all that read or write the state the program's own code does.
    /// Of a static that no other object names LLVM knows every use, so it keeps a value of it in a
    /// register past the calls that don't touch it (bench/async/context_get ran 2.4 % more instructions, whose
    /// loop reads the scheduler's state, with eleven functions linked that it never calls).
    fn leave_out(&self, objects: &mut [Option<Vec<u8>>]) {
        let (program, refs) = (self.program, &self.refs);
        let here = |objects: &[Option<Vec<u8>>]| -> Vec<usize> {
            (0..objects.len())
                .filter(|&f| program.funcs[f].linkage != vir::Linkage::Import)
                .filter(|&f| objects[self.root[f]].is_none())
                .collect()
        };
        // (Twice: what such a one only hands on is for the next.)
        for _ in 0..2 {
            for g in reached(refs, here(objects)).1 {
                if self.weight(self.root[g]) < SMALL {
                    objects[self.root[g]] = None;
                }
            }
        }
        // The program's own code, and what is compiled here of std that it calls.
        let mut own = here(objects);
        own.retain(|&f| !of_std(&program.funcs[f].symbol));
        let calls = own
            .iter()
            .flat_map(|&f| refs.funcs[f].calls.keys().copied());
        let called: Vec<usize> = calls.filter(|&g| objects[self.root[g]].is_none()).collect();
        let statics_of = |f: usize| refs.funcs[f].statics.iter().copied();
        let state: BTreeSet<usize> = (own.into_iter().chain(called))
            .flat_map(statics_of)
            .filter(|&s| program.statics[s].mutable.is_some())
            .collect();
        for f in 0..objects.len() {
            if statics_of(f).any(|s| state.contains(&s)) {
                objects[self.root[f]] = None;
            }
        }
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

/// The start of an object's key: how it is compiled for `target`. (Not by which clang: another one's
/// object is as right, and a program may be compiled by another than its toolchain's functions were.)
fn compiled_for(target: &Target) -> blake3::Hasher {
    let mut key = blake3::Hasher::new();
    for part in [
        "velt ready function 1",
        crate::clang::opt_flag(),
        &target.clang_triple(),
        target.cpu_arg().as_deref().unwrap_or_default(),
        target.deployment_target_arg().unwrap_or_default(),
    ] {
        key.update(part.as_bytes());
        key.update(b"\0");
    }
    key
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
    let mut taken = vec![None; n];
    for (&f, object) in roots.iter().zip(found) {
        taken[f] = object?;
    }
    functions.leave_out(&mut taken);
    let is_ready: Vec<bool> = root.iter().map(|&f| taken[f].is_some()).collect();
    if std::env::var_os("VELT_STD_FUNCTIONS_SAY").is_some() {
        functions.say(&is_ready);
    }
    if !is_ready.contains(&true) {
        return Ok(None);
    }
    // The rest in units as a program of its size, and the scheduler apart where it is in the whole program.
    let weight = |of: &dyn Fn(usize) -> bool| -> usize {
        ((0..n).filter(|&f| !is_ready[f] && of(f)))
            .map(|f| refs.weights[f])
            .sum()
    };
    let large = weight(&|_| true) >= ONE_UNIT_BELOW;
    let executor = super::executor_apart(program)
        && weight(&|f| is_executor(&program.funcs[f].symbol)) >= EXECUTOR_LEFT;
    let linked = Linked::of(&functions, is_ready);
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
    // Of a text or a table that an object has too, the linker keeps one (std's powers of ten are 10 KB).
    plan.units.iter_mut().for_each(|u| u.ready = true);
    // A function an object defines is seen from outside.
    for (seen, ready) in plan.shared.funcs.iter_mut().zip(&linked.functions) {
        *seen |= ready;
    }
    let caps = Caps::of_units(program, &plan.shared.funcs);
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
    /// Those of `functions` that `is_ready` says.
    fn of(functions: &Functions, is_ready: Vec<bool>) -> Linked {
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
            functions: is_ready,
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
        near(program, refs, &among, of.iter().copied(), NEAR)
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
    // (The wrappers of std's allocator are velt_opt's: velt_vir `heap`.)
    symbol.starts_with("velt.heap.")
        || side_of(symbol) != OWN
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Has every function, as an object of no bytes.
    struct Everything;

    impl ReadyFunctions for Everything {
        fn get(&self, _key: &[u8; 32]) -> Option<Vec<u8>> {
            Some(vec![])
        }
    }

    /// A text that several units of a large program use, and a table that an object names, stays each
    /// unit's own: as one unit's for all it was defined by each of them, and the program didn't link.
    #[test]
    fn a_text_of_several_units_is_each_ones_own() {
        use crate::tests::builder::*;
        use velt_vir::vir::{Callee, Const, Operand, Rvalue, Ty};
        let mut pb = ProgramBuilder::new();
        let text = pb.stat(b"a text", 1);
        let table = pb.stat_with(&[0; 8], 8, vec![(0, Const::Static(text))]);
        let address = |s| Rvalue::Use(Operand::Const(Const::Static(s), Ty::Ptr));
        let mut using = |name: &str, what, statements: usize| {
            let mut fb = FuncBuilder::internal(name, &[], Ty::Ptr);
            let b = fb.block();
            let p = fb.local(Ty::Ptr);
            for _ in 0..statements {
                fb.assign(b, p, address(what));
            }
            fb.ret(b, copy_local(p));
            pb.add(fb.finish())
        };
        let mut all = vec![using("_V3stdP1aN1f", table, SMALL)];
        for n in 0..8 {
            all.push(using(&format!("_V4mainN1{n}"), text, ONE_UNIT_BELOW / 6));
        }
        let mut fb = FuncBuilder::export("velt_main", &[], Ty::I32);
        let mut b = fb.block();
        for f in all {
            let p = fb.local(Ty::Ptr);
            b = fb.call(b, Callee::Func(f), vec![], Some(p));
        }
        fb.ret(b, int(0, Ty::I32));
        pb.add(fb.finish());
        let mut program = pb.finish();
        for s in &mut program.statics {
            s.address_free = s.relocs.is_empty();
        }
        let target = crate::target::normalize("x86_64-unknown-linux-gnu").unwrap();
        let ready = plan(&program, &target, &Everything).unwrap().unwrap();
        let (text, table) = (text.0 as usize, table.0 as usize);
        let having = |s| {
            ready
                .plan
                .units
                .iter()
                .filter(|u| u.statics.contains(&s))
                .count()
        };
        assert!(ready.plan.units.len() > 1 && having(text) > 1);
        assert!(!ready.plan.shared.statics[text]);
        assert!(ready.plan.shared.statics[table] && having(table) == 1);
    }

    /// Small functions that the program's code calls are compiled with it, and so is what has a static that
    /// the program's code has; the others are linked.
    #[test]
    fn what_the_programs_code_is_near_to_is_compiled_with_it() {
        use crate::tests::builder::*;
        use velt_vir::vir::{Callee, Const, Operand, Rvalue, Ty};
        let mut pb = ProgramBuilder::new();
        let (state, other) = (pb.stat(&[0; 8], 8), pb.stat(&[1; 8], 8));
        let mut function = |name: &str, what, statements, calls: &[vir::FuncId]| {
            let mut fb = match name {
                "velt_main" => FuncBuilder::export(name, &[], Ty::Ptr),
                _ => FuncBuilder::internal(name, &[], Ty::Ptr),
            };
            let mut b = fb.block();
            let p = fb.local(Ty::Ptr);
            for _ in 0..statements {
                let address = Operand::Const(Const::Static(what), Ty::Ptr);
                fb.assign(b, p, Rvalue::Use(address));
            }
            for &f in calls {
                b = fb.call(b, Callee::Func(f), vec![], Some(p));
            }
            fb.ret(b, copy_local(p));
            pb.add(fb.finish())
        };
        let last = function("_V3stdP1aN4last", other, SMALL - 10, &[]);
        let inner = function("_V3stdP1aN5inner", other, 9, &[last]);
        let far = function("_V3stdP1aN3far", other, 9, &[]);
        let large = function("_V3stdP1aN5large", other, SMALL, &[far, far, last]);
        let sharing = function("_V3stdP1aN7sharing", state, SMALL, &[]);
        let hub = function(
            "_V3stdP1aN3hub",
            other,
            SMALL,
            &[sharing, sharing, far, inner],
        );
        let small = function("_V3stdP1aN5small", other, 9, &[inner]);
        function(
            "velt_main",
            state,
            1,
            &[small, small, large, hub, large, hub],
        );
        let mut program = pb.finish();
        program.statics[0].mutable = Some(0);
        let target = crate::target::normalize("x86_64-unknown-linux-gnu").unwrap();
        let ready = plan(&program, &target, &Everything).unwrap().unwrap();
        let here: Vec<&str> = (ready.plan.units.iter().flat_map(|u| &u.defines))
            .map(|&f| program.funcs[f].symbol.trim_start_matches("_V3stdP1a"))
            .collect();
        assert_eq!(here, ["N5inner", "N7sharing", "N5small", "velt_main"]);
    }

    #[test]
    fn another_target_finds_nothing() {
        let key = |triple: &str| {
            let target = crate::target::normalize(triple).unwrap();
            *compiled_for(&target).finalize().as_bytes()
        };
        let linux = key("x86_64-unknown-linux-gnu");
        assert_eq!(linux, key("x86_64-unknown-linux-gnu"));
        assert_ne!(linux, key("aarch64-unknown-linux-gnu"));
        assert_ne!(linux, key("x86_64-pc-windows-msvc"));
    }
}
