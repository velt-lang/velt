//! One copy of a std function in a program that links several of std's kept objects (#7417). Each
//! object is compiled in a world of its own, with a copy of everything it calls: `appendSlow` was
//! in five of the eight prebuilt hook objects a small release program links, which made it a
//! quarter larger.
//!
//! [`by_meaning`] gives such a function a name of its meaning, its symbol and the hash of the code
//! of everything it reaches, and makes it an export whose name ends as
//! `velt_codegen_llvm::SHARED` says. The backend emits it as C++'s inline functions are
//! (`linkonce_odr hidden`), so the linker keeps one of the copies. They need not be the same
//! machine code, as each object inlines as it likes; any of them does what the others do, with
//! the signature lowering gave it (an export's isn't changed by the optimizer). Code compiled with
//! cleanup pads has another name than code without them. A shared function, and what it calls,
//! assumes nothing of its parameters that its object's program made true
//! ([`Assumed::Conservative`]): the calls of another object are not that program's.
//!
//! Not shared, and private to each object as before: a function whose address is taken (the
//! address may say who it is), one that reaches a word of the object's own, one that `@inline`
//! has inlined everywhere, and the small ones, which are inlined anyway.

use std::collections::HashSet;

use velt_build_cache::{Key, KeyHasher};
use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{self, Const, Linkage, Operand};

use super::key::Assumed;
use super::select;

/// The statements and terminators from which a function is shared.
const LEAST: usize = 6;

/// What each function of `program` is: its symbol and code. Taken as lowered, before the object's
/// entry points get their names: `append` is an entry of one object, and any function to others.
pub(super) fn code(program: &vir::Program) -> Vec<Key> {
    let canon = Canon::new(program, Mode::Link);
    (program.funcs.iter())
        .map(|f| {
            let mut h = KeyHasher::new();
            h.part(f.symbol.as_bytes());
            h.part(canon.text(f).as_bytes());
            let attrs = Assumed::Conservative.attrs(&f.param_attrs);
            h.part(format!("{attrs:?}{:?}", f.inline).as_bytes());
            h.finish()
        })
        .collect()
}

/// Name the functions of `program` (not optimized, its functions those `code` was taken of) that
/// other objects may have too by what they mean, for `target` and `cpu` (module docs).
pub(super) fn by_meaning(
    program: &mut vir::Program,
    code: &[Key],
    target: &str,
    cpu: Option<&str>,
) {
    let n = program.funcs.len();
    let mut addressed: HashSet<usize> = HashSet::new();
    for f in &program.funcs {
        select::visit(f, &mut |op| {
            if let Operand::Const(Const::Func(g), _) = op {
                addressed.insert(g.0 as usize);
            }
        });
    }
    for s in &program.statics {
        for (_, to) in &s.relocs {
            if let Const::Func(g) = to {
                addressed.insert(g.0 as usize);
            }
        }
    }
    let size = |f: &vir::Function| f.blocks.iter().map(|b| b.stmts.len() + 1).sum::<usize>();
    let shared = |i: usize| {
        let f = &program.funcs[i];
        f.linkage == Linkage::Internal
            && !f.blocks.is_empty()
            && f.symbol.starts_with("_V3std")
            && f.inline != vir::Inline::Always
            && !f.baseline
            && !f.stops_unwind
            && !f.is_poll
            && size(f) >= LEAST
            && !addressed.contains(&i)
    };
    let candidates: Vec<usize> = (0..n).filter(|&i| shared(i)).collect();
    if candidates.is_empty() {
        return;
    }
    let calls: Vec<Vec<usize>> = program.funcs.iter().map(select::referenced).collect();
    let own_word: Vec<bool> = (0..n).map(|i| names_own_word(program, i)).collect();
    let pads = super::prebuilt_pair::catches(program);
    let mut names = vec![];
    let mut reached: HashSet<usize> = HashSet::new();
    for i in candidates {
        let mut set = std::collections::BTreeSet::from([i]);
        let mut todo = vec![i];
        while let Some(j) = todo.pop() {
            todo.extend(calls[j].iter().copied().filter(|&c| set.insert(c)));
        }
        if set.iter().any(|&j| own_word[j]) {
            continue;
        }
        reached.extend(&set);
        let mut parts: Vec<_> = set.iter().map(|&j| code[j].0).collect();
        parts.sort_unstable();
        let mut h = KeyHasher::new();
        h.part(target.as_bytes());
        h.part(cpu.unwrap_or("").as_bytes());
        h.part(&[u8::from(pads)]);
        h.part(&code[i].0);
        parts.iter().for_each(|p| {
            h.part(p);
        });
        let hash = h.finish().hex();
        let symbol = &program.funcs[i].symbol;
        names.push((
            i,
            format!("{symbol}${}{}", &hash[..16], velt_codegen_llvm::SHARED),
        ));
    }
    // What holds of every call in this object needn't hold of another's calls.
    for j in reached {
        let attrs = &mut program.funcs[j].param_attrs;
        *attrs = Assumed::Conservative.attrs(attrs);
    }
    for (i, name) in names {
        let f = &mut program.funcs[i];
        f.symbol = name;
        f.linkage = Linkage::Export;
    }
}

/// Does the code of function `i` name a word that is the object's own (a static atomic it
/// defines), through the statics it names?
fn names_own_word(program: &vir::Program, i: usize) -> bool {
    let mut todo = vec![];
    select::visit(&program.funcs[i], &mut |op| {
        if let Operand::Const(Const::Static(s), _) = op {
            todo.push(s.0 as usize);
        }
    });
    let mut seen = HashSet::new();
    while let Some(s) = todo.pop() {
        if !seen.insert(s) {
            continue;
        }
        let data = &program.statics[s];
        if data.mutable.is_some() && data.linkage != Linkage::Import {
            return true;
        }
        todo.extend(data.relocs.iter().filter_map(|(_, to)| match to {
            Const::Static(t) => Some(t.0 as usize),
            _ => None,
        }));
    }
    false
}
