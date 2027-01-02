//! The generated phase of a check (docs/internals/design/source-generators.md "Compilation"):
//! the generated modules the driver added ([`super::GenInput`]) are collected and checked once
//! the program's bodies are, when the instances they were generated for can be found again.
//!
//! Each instance a generator wrote names its types by handles ([`super::handles`]): positions
//! in the walk from the type arguments of a demanded instance, identified by its fingerprint.
//! So the phase computes the demand, walks each demanded instance's types, and then collects
//! and checks the generated modules whose instances are all demanded, and with them each instance
//! their code names a type through (another module's, maybe). Their code may demand more
//! instances (generated in a later round, whose module waits for that demand), so it repeats
//! until no module becomes ready. A module with one that is not demanded any more (offered from an
//! earlier build, or made in an earlier round, for types that changed) is left out, and the
//! instances its code would have bound are missing, so they are generated again.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{demand, handles, model, GenInstance};
use crate::ctx::{Ctx, Item};
use crate::hir::{DefId, TyId, TyKind};
use velt_common::Span;

/// An instance's key, the model ids of its type arguments and its walk's types ([`keys`]).
pub(crate) type Key = (String, Vec<u32>, Vec<TyId>);

/// The key of each instance in `found` (its fingerprint, with `-<n>` for the `n`th other
/// instance of the same fingerprint, in demand order), with its walk's types.
pub(crate) fn keys(
    cx: &mut Ctx,
    builder: &mut model::Builder,
    found: &[demand::Instance],
) -> Vec<Key> {
    let mut sigs: FxHashMap<DefId, String> = FxHashMap::default();
    let mut seen: FxHashMap<String, u32> = FxHashMap::default();
    // Instances of one fingerprint are numbered by what they are, not by the order the walk met
    // them, which follows `DefId`s: that depends on when std modules were added (`std_load`).
    let mut order: Vec<usize> = (0..found.len()).collect();
    let rank: Vec<(String, Option<(u32, u32)>)> = (found.iter())
        .map(|(g, targs, _)| {
            let shown: Vec<String> = targs.iter().map(|t| cx.display(*t)).collect();
            let sites = cx.gen.binding.walked.sites.get(&(*g, targs.clone()));
            let first = sites.and_then(|s| s.iter().map(|s| (s.lo, s.hi)).min());
            (shown.join(", "), first)
        })
        .collect();
    order.sort_by(|a, b| rank[*a].cmp(&rank[*b]).then(a.cmp(b)));
    let mut out: Vec<Option<Key>> = (0..found.len()).map(|_| None).collect();
    for i in order {
        let (g, targs, _) = &found[i];
        let sig = match sigs.get(g) {
            Some(s) => s.clone(),
            None => {
                let s = super::gen_function(cx, *g).map(|f| f.signature());
                let s = s.unwrap_or_default();
                sigs.insert(*g, s.clone());
                s
            }
        };
        let (roots, tys) = handles::walk(builder, cx, targs);
        let fp = builder.model.fingerprint(&roots, &sig);
        let n = seen.entry(fp.clone()).or_insert(0);
        let key = match *n {
            0 => fp,
            n => format!("{fp}-{n}"),
        };
        *n += 1;
        out[i] = Some((key, roots, tys));
    }
    out.into_iter().flatten().collect()
}

/// Notes what the program demands so far, for an editor ([`super::Asked`]).
pub(crate) fn note_asked(cx: &mut Ctx) {
    let found = crate::timings::pass("generated::demand", || demand::compute(cx));
    if found.is_empty() {
        cx.gen.asked = vec![];
        return;
    }
    let mut builder = model::Builder::new();
    let keyed = crate::timings::pass("generated::keys", || keys(cx, &mut builder, &found));
    let mut asked: Vec<super::Asked> = (found.iter().zip(keyed))
        .map(|((function, ..), (key, _, tys))| {
            let of_types = tys.iter().filter_map(|t| match cx.ty.kind(*t) {
                TyKind::Adt(d, _) | TyKind::Dyn(d, _) | TyKind::Closure(d) => Some(*d),
                _ => None,
            });
            let spans = of_types
                .chain([*function])
                .map(|d| cx.def_spans[d.0 as usize]);
            let mut files: Vec<_> = (spans.filter(|s| *s != Span::DUMMY))
                .map(|s| s.file)
                .collect();
            files.sort_unstable();
            files.dedup();
            super::Asked { key, files }
        })
        .collect();
    asked.sort();
    cx.gen.asked = asked;
}

/// Collect, check and bind the generated modules of `cx.gen.input`, and, when the driver generates
/// during the check (`Ctx::generate`), the code of the instances still missing then.
pub(crate) fn run(cx: &mut Ctx) {
    if cx.ide.is_some() {
        note_asked(cx);
    }
    let has_modules = cx.gen.input.as_ref().is_some_and(|g| !g.modules.is_empty());
    // Only the models and `whole_copies::find` read what it finds, before `analyze_after_phase` asks
    // the same.
    crate::type_level::instances::reach_spreads(cx);
    if !(has_modules || cx.gen.generate.is_some()) || !cx.has_generated_fns() {
        crate::object_copies::whole_copies::find(cx, &[]);
        return;
    }
    // The std modules loaded on demand are here by now, for what was generated for them.
    crate::generating::add_waiting(cx);
    let mut pending: Vec<(usize, String)> = match &cx.gen.input {
        Some(gen) => (gen.modules.iter())
            .filter(|gm| !cx.gen.binding.collected.contains(&gm.path))
            .filter_map(|gm| Some((index(cx, &gm.path)?, gm.path.clone())))
            .collect(),
        None => vec![],
    };
    // The instances whose types each module's code names, read once.
    let mut named: FxHashMap<String, FxHashSet<String>> = FxHashMap::default();
    let mut builder = model::Builder::new();
    // The demand and its keys, computed again only once checked code may have added to them:
    // the modules generated for a demand are demanded by it.
    let mut known: Option<(Vec<demand::Instance>, Vec<Key>)> = None;
    let mut looked_late = false;
    loop {
        let (found, keyed) = match known.take() {
            Some(k) => k,
            None => {
                let found = crate::timings::pass("generated::demand", || demand::compute(cx));
                // Before the models are made: the types `JSON.parse<T>` reads carry their own
                // key order.
                let reached: Vec<_> = found.iter().map(|(d, a, _)| (*d, a.clone())).collect();
                crate::key_order::note_parsed(cx, &reached);
                crate::key_order::note_filled(cx, &reached);
                let written: Vec<TyId> = reached.iter().flat_map(|(_, a)| a.clone()).collect();
                crate::object_copies::whole_copies::find(cx, &written);
                // Only a check that keeps itself compares it (`kept`): no copy otherwise.
                if cx.body_records.is_some() {
                    cx.gen.binding.last_found = Some(
                        found
                            .iter()
                            .map(|(g, targs, _)| (*g, targs.clone()))
                            .collect(),
                    );
                }
                let keyed =
                    crate::timings::pass("generated::keys", || keys(cx, &mut builder, &found));
                // A type whose fields never end: the program is refused for it
                // (`crate::expansive_types`), and no code can be generated.
                if cx.objects.expansive_cut.is_some() {
                    return;
                }
                for (key, _, tys) in &keyed {
                    (cx.gen.binding.handles.walks)
                        .entry(key.clone())
                        .or_insert_with(|| tys.clone());
                }
                (found, keyed)
            }
        };
        let gen = cx.gen.input.clone().unwrap_or_default();
        let walks = &cx.gen.binding.handles.walks;
        let demanded =
            |i: &&GenInstance| i.fingerprint.is_empty() || walks.contains_key(&i.fingerprint);
        for (m, path) in &pending {
            (named.entry(path.clone())).or_insert_with(|| handles::named(&cx.modules[*m].ast));
        }
        let (ready, waiting): (Vec<_>, Vec<_>) = pending.into_iter().partition(|(_, path)| {
            (gen.instances.iter())
                .filter(|i| i.body_module == *path)
                .all(|i| demanded(&i))
                && named[path].iter().all(|key| walks.contains_key(key))
        });
        pending = waiting;
        if !ready.is_empty() {
            let ms: Vec<usize> = ready.iter().map(|(m, _)| *m).collect();
            (cx.gen.binding.collected).extend(ready.iter().map(|(_, p)| p.clone()));
            let defs = crate::timings::pass("generated::collect", || {
                crate::collect::collect_generated(cx, &ms)
            });
            crate::timings::pass("generated::check", || {
                crate::body::check_generated(cx, &defs)
            });
            for (_, path) in &ready {
                for inst in gen.instances.iter().filter(|i| i.body_module == *path) {
                    bind(cx, inst);
                }
            }
            // By units, std's glue the bound instances reach is checked for the program now.
            crate::units::glue::after_generated(cx);
            // Without a generator and nothing waiting, what the checked code demands is the
            // final check's (`super::instances`): nothing here can use it.
            if pending.is_empty() && cx.gen.generate.is_none() {
                break;
            }
            continue;
        }
        // What a given module waits for may be asked for only after this phase ([`demand::of_unit::late`]). Looked for once,
        // and only what has code is taken: nothing is generated, or refused, for the rest.
        if !pending.is_empty() && !std::mem::replace(&mut looked_late, true) {
            let late = demand::of_unit::late(cx);
            let waits: FxHashSet<&str> = (gen.instances.iter())
                .filter(|i| pending.iter().any(|(_, path)| i.body_module == *path))
                .map(|i| i.fingerprint.as_str())
                .collect();
            let keyed_late = keys(cx, &mut builder, &late);
            let walks = &mut cx.gen.binding.handles.walks;
            let mut more = false;
            for (key, _, tys) in keyed_late {
                if waits.contains(key.as_str()) && !walks.contains_key(&key) {
                    walks.insert(key, tys);
                    more = true;
                }
            }
            if more {
                known = Some((found, keyed));
                continue;
            }
        }
        // Nothing more to collect: the driver generates what is still missing, if it can now.
        let Some(generator) = cx.gen.generate else {
            break;
        };
        // One that stopped the check (it failed, or made code the check cannot add) is not asked
        // again by the check's later rounds: its answer stands (`generating::stopped`), and each
        // call would run the generators once more for it.
        if generator.stopped() {
            break;
        }
        // By units a walk made meanwhile follows a generated function to its bodies, as in
        // [`super::instances`].
        let bound = match cx.units {
            true => cx.gen.binding.bound.clone(),
            false => std::mem::take(&mut cx.gen.binding.bound),
        };
        let demand = super::demand_with_keys(cx, &found, &bound, &keyed);
        cx.gen.binding.bound = bound;
        match demand {
            Some(d) if !d.requests.is_empty() => {
                if !generate(cx, generator, &d, &mut pending) {
                    break;
                }
                known = Some((found, keyed));
            }
            _ => break,
        }
    }
    if !pending.is_empty() {
        cx.gen.binding.stale = true;
    }
}

fn index(cx: &Ctx, path: &str) -> Option<usize> {
    cx.modules.iter().position(|m| m.path == path)
}

/// Have the driver generate the code `demand` asks for, and add its modules to the check
/// (pending collection): false when it could not or made none, or made code that needs the
/// source rewrites a check makes before it starts (`needs_rewrite`), so the driver checks again
/// with it.
fn generate<'m>(
    cx: &mut Ctx<'m>,
    generator: &'m super::Generator<'m>,
    demand: &super::Demand,
    pending: &mut Vec<(usize, String)>,
) -> bool {
    let Some(batch) = (generator.run)(demand) else {
        generator.state.borrow_mut().failed = true;
        return false;
    };
    if batch.sources.iter().any(|m| needs_rewrite(&m.ast)) {
        generator.state.borrow_mut().restart = true;
        return false;
    }
    // No module for the demand (the driver does not know the module that declares the function):
    // asked again it would answer the same, for ever. The instances stay without code, which
    // the check then returns as its demand.
    if batch.sources.is_empty() {
        return false;
    }
    for src in batch.sources {
        let declaring = (batch.input.modules.iter())
            .find(|g| g.path == src.path)
            .and_then(|g| index(cx, &g.declaring));
        let Some(declaring) = declaring else {
            generator.state.borrow_mut().restart = true;
            return false;
        };
        let path = src.path.clone();
        let Some(kept) = generator.keep(src) else {
            generator.state.borrow_mut().restart = true;
            return false;
        };
        let m = cx.add_module(kept, declaring);
        pending.push((m, path));
    }
    let gen = std::rc::Rc::make_mut(cx.gen.input.get_or_insert_with(Default::default));
    gen.extend(batch.input.clone());
    generator.state.borrow_mut().input.extend(batch.input);
    true
}

/// Whether generated module `m` holds something one of the source rewrites a check makes before
/// it starts would change (`crate::check_timed`): a closure, a nested declaration, `globalThis`,
/// `Object.defineProperty`, an item other than a function, a constant or a type alias, or two
/// declarations of one name; or something the scan of the program's modules tells the whole check
/// (`crate::source_scans::tells_the_check`: `Object.create(null)`, #8421). Such code is checked in
/// a check of its own.
pub fn needs_rewrite(m: &velt_syntax::ast::Module) -> bool {
    use velt_syntax::ast::{ExprKind, ItemKind, StmtKind};
    use velt_syntax::visit::{walk_module, Visit};
    struct Finder(bool);
    impl<'a> Visit<'a> for Finder {
        fn stmt(&mut self, s: &'a velt_syntax::ast::Stmt) {
            self.0 |= matches!(s.kind, StmtKind::Item(_));
        }
        fn expr(&mut self, e: &'a velt_syntax::ast::Expr) {
            self.0 |= match &e.kind {
                ExprKind::Arrow { .. } | ExprKind::Function(_) => true,
                ExprKind::Ident(id) => id.name == "globalThis" || id.name == "defineProperty",
                ExprKind::Member { prop, .. } => {
                    prop.name == "defineProperty" || prop.name == "defineProperties"
                }
                _ => false,
            };
        }
    }
    let mut names = rustc_hash::FxHashSet::default();
    for item in &m.items {
        let name = match &item.kind {
            ItemKind::Function(f) => &f.sig.name.name,
            ItemKind::TypeAlias(a) => &a.name.name,
            ItemKind::Var(_) => continue,
            _ => return true,
        };
        if !names.insert(name.as_str()) {
            return true;
        }
    }
    let mut f = Finder(false);
    walk_module(m, &mut f);
    f.0 || crate::source_scans::tells_the_check(m)
}

/// Bind instance `inst` (of a collected module) to its generated body.
fn bind(cx: &mut Ctx, inst: &GenInstance) {
    let index = |cx: &Ctx, path: &str| cx.modules.iter().position(|m| m.path == path);
    let def = |cx: &Ctx, m: usize, name: &str| match cx.scopes[m].items.get(name) {
        Some(Item::Def(d)) => Some(*d),
        _ => None,
    };
    let f = index(cx, &inst.module).and_then(|m| def(cx, m, &inst.function));
    let body = index(cx, &inst.body_module).and_then(|m| def(cx, m, &inst.body));
    let (Some(f), Some(body)) = (f, body) else {
        cx.err(
            format!(
                "ICE: generated code names an instance `{}` of `{}` that is not there",
                inst.body, inst.function
            ),
            velt_common::Span::DUMMY,
        );
        return;
    };
    let targs: Option<Vec<TyId>> = (inst.type_args.iter())
        .map(|h| {
            let (key, i) = handles::parse(h)?;
            cx.gen.binding.handles.get(&key, i)
        })
        .collect();
    match targs {
        Some(targs) => {
            cx.gen.binding.bound.insert((f, targs), body);
        }
        None => cx.gen.binding.stale = true,
    }
}
