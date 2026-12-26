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
//! cleanup pads has another name than code without them. What the code may assume of its
//! parameters (`noalias`, `readonly`, …: facts of the whole program it was lowered in) is in the
//! name as well: every object that has the name found the same facts for its own calls.
//!
//! Not shared, and private to each object as before: a function whose address is taken (the
//! address may say who it is), one that reaches a word of the object's own, one that `@inline`
//! has inlined everywhere, and those that are inlined anyway: the small ones, and one called from
//! a single place of the object, unless `@noInline` keeps it a call. The object of the start-up
//! check's work shares nothing: it is compiled for the baseline CPU, as it runs before anything
//! knows what the CPU has, and another object's copy may use what the build's CPU has.

use std::collections::{BTreeSet, HashSet};

use velt_build_cache::{Key, KeyHasher};
use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{self, Const, Linkage, Operand};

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
            h.part(format!("{:?}{:?}", f.param_attrs, f.inline).as_bytes());
            h.finish()
        })
        .collect()
}

/// What function `i`, which reaches the functions `set` ([`closure`]), means: its own code
/// ([`code`]) and theirs. Two functions of one meaning do the same, in whatever program and for
/// whatever target they are compiled.
fn meaning(code: &[Key], set: &BTreeSet<usize>, i: usize) -> Key {
    let mut parts: Vec<_> = set.iter().map(|&j| code[j].0).collect();
    parts.sort_unstable();
    let mut h = KeyHasher::new();
    h.part(&code[i].0);
    parts.iter().for_each(|p| {
        h.part(p);
    });
    h.finish()
}

/// `i` and every function it reaches by `calls` (each function's `select::referenced`).
fn closure(calls: &[Vec<usize>], i: usize) -> BTreeSet<usize> {
    let mut set = BTreeSet::from([i]);
    let mut todo = vec![i];
    while let Some(j) = todo.pop() {
        todo.extend(calls[j].iter().copied().filter(|&c| set.insert(c)));
    }
    set
}

/// Name the functions of `program` (not optimized, its functions those `code` was taken of) that
/// other objects may have too by what they mean, for `target` and `cpu` (module docs).
pub(super) fn by_meaning(
    program: &mut vir::Program,
    code: &[Key],
    target: &str,
    cpu: Option<&str>,
) {
    if velt_vir::start_up::does_the_work(program) {
        return;
    }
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
    let calls: Vec<Vec<usize>> = program.funcs.iter().map(select::referenced).collect();
    let mut sites = vec![0usize; n];
    calls.iter().flatten().for_each(|&c| sites[c] += 1);
    let size = |f: &vir::Function| f.blocks.iter().map(|b| b.stmts.len() + 1).sum::<usize>();
    let shared = |i: usize| {
        let f = &program.funcs[i];
        f.linkage == Linkage::Internal
            && !f.blocks.is_empty()
            && f.symbol.starts_with("_V3std")
            && f.inline != vir::Inline::Always
            && (sites[i] > 1 || f.inline == vir::Inline::Never)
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
    let own_word: Vec<bool> = (0..n).map(|i| names_own_word(program, i)).collect();
    let pads = super::prebuilt_pair::catches(program);
    let mut names = vec![];
    for i in candidates {
        let set = closure(&calls, i);
        if set.iter().any(|&j| own_word[j]) {
            continue;
        }
        let mut h = KeyHasher::new();
        h.part(target.as_bytes());
        h.part(cpu.unwrap_or("").as_bytes());
        h.part(&[u8::from(pads)]);
        h.part(&meaning(code, &set, i).0);
        let hash = h.finish().hex();
        let symbol = &program.funcs[i].symbol;
        names.push((
            i,
            format!("{symbol}${}{}", &hash[..16], velt_codegen_llvm::SHARED),
        ));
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

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::{
        BasicBlock, Callee, FuncId, Function, Local, LocalDecl, ParamAttrs, Place, Rvalue,
        StaticData, StaticId, Stmt, Terminator, Ty,
    };

    /// `name(p: ptr) -> i64`, past [`LEAST`], calling the functions `callees` with `p`.
    fn calling(name: &str, callees: &[u32]) -> Function {
        let mut f = Function::new(name.into(), vec![Ty::Ptr], Ty::I64, Linkage::Internal);
        f.inline = vir::Inline::Never;
        f.locals = vec![LocalDecl::new(Ty::Ptr, None), LocalDecl::new(Ty::I64, None)];
        f.param_attrs = vec![ParamAttrs {
            noalias: true,
            ..ParamAttrs::default()
        }];
        for (n, &c) in callees.iter().enumerate() {
            f.blocks.push(BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: Callee::Func(FuncId(c)),
                    args: vec![Operand::Copy(Place::local(Local(0)))],
                    dest: Some(Place::local(Local(1))),
                    next: vir::BlockId(n as u32 + 1),
                    unwind: None,
                },
            });
        }
        f.blocks.push(BasicBlock {
            stmts: (0..LEAST).map(|_| Stmt::Nop).collect(),
            term: Terminator::Return(Operand::Copy(Place::local(Local(1)))),
        });
        f
    }

    fn named(mut program: vir::Program, cpu: Option<&str>) -> vir::Program {
        let code = code(&program);
        by_meaning(&mut program, &code, "x86_64-unknown-linux-gnu", cpu);
        program
    }

    fn symbols(funcs: Vec<Function>) -> Vec<String> {
        let p = named(
            vir::Program {
                funcs,
                ..vir::Program::default()
            },
            None,
        );
        p.funcs.into_iter().map(|f| f.symbol).collect()
    }

    /// One function has one name in every object that has it, wherever it stands there; another
    /// callee, however deep, another CPU and another attribute of the type make another name.
    #[test]
    fn a_name_stands_for_what_the_function_does() {
        let one = symbols(vec![calling("_V3stdN1f", &[1]), calling("_V3stdN1g", &[])]);
        let two = symbols(vec![
            calling("_V3stdN5other", &[]),
            calling("_V3stdN1g", &[]),
            calling("_V3stdN1f", &[1]),
        ]);
        assert!(one[0].starts_with("_V3stdN1f$") && one[0].ends_with(velt_codegen_llvm::SHARED));
        assert_eq!((&one[0], &one[1]), (&two[2], &two[1]));
        let deeper = symbols(vec![
            calling("_V3stdN1f", &[1]),
            calling("_V3stdN1g", &[2]),
            calling("_V3stdN1h", &[]),
        ]);
        assert_ne!(one[0], deeper[0]);
        let mut sized = calling("_V3stdN1f", &[1]);
        sized.param_attrs[0].dereferenceable = 8;
        assert_ne!(one[0], symbols(vec![sized, calling("_V3stdN1g", &[])])[0]);
        let program = || vir::Program {
            funcs: vec![calling("_V3stdN1f", &[])],
            ..vir::Program::default()
        };
        let cpus = [None, Some("native")].map(|c| named(program(), c).funcs[0].symbol.clone());
        assert_ne!(cpus[0], cpus[1]);
    }

    /// What a function, or one it reaches, may assume of its parameters is kept and is part of the
    /// name: a copy that assumes more never stands for one whose calls don't make it true.
    #[test]
    fn what_a_function_assumes_is_in_its_name() {
        let mut small = calling("_V3stdN1g", &[]);
        small.blocks[0].stmts.clear();
        let funcs = vec![calling("_V3stdN1f", &[1]), small];
        for i in 0..2 {
            let mut plain = funcs.clone();
            plain[i].param_attrs[0].noalias = false;
            assert_ne!(symbols(funcs.clone())[0], symbols(plain)[0], "{i}");
        }
        let p = named(
            vir::Program {
                funcs,
                ..vir::Program::default()
            },
            None,
        );
        assert_eq!(p.funcs[0].linkage, Linkage::Export);
        // Too small to share, but called by the one that is.
        assert_eq!(p.funcs[1].linkage, Linkage::Internal);
        assert!(p.funcs.iter().all(|f| f.param_attrs[0].noalias));
    }

    /// A function called from one place is inlined there, so it stays its object's.
    #[test]
    fn a_function_called_once_stays_private() {
        let mut once = calling("_V3stdN4once", &[]);
        once.inline = vir::Inline::Default;
        let mut twice = calling("_V3stdN5twice", &[]);
        twice.inline = vir::Inline::Default;
        let of = symbols(vec![calling("_V3stdN1f", &[1, 2, 2]), once, twice]);
        assert_eq!(of[1], "_V3stdN4once");
        assert!(of[2].ends_with(velt_codegen_llvm::SHARED));
    }

    /// A program with cleanup pads names its functions apart from one without.
    #[test]
    fn pads_make_another_name() {
        let program = |pads: bool| {
            let mut p = vir::Program {
                funcs: vec![calling("_V3stdN1f", &[])],
                ..vir::Program::default()
            };
            if pads {
                let (params, ret) = velt_vir::eh::resume_signature();
                p.externs.push(vir::ExternFn {
                    symbol: velt_vir::eh::RESUME.into(),
                    params,
                    ret,
                    noreturn: true,
                    host: None,
                    c_decl: None,
                    variadic: false,
                    c_abi: None,
                });
            }
            named(p, None).funcs[0].symbol.clone()
        };
        assert_ne!(program(false), program(true));
    }

    /// A function whose address is taken stays its object's, and so does one that reaches a word
    /// the object owns, however deep.
    #[test]
    fn an_address_and_a_word_of_its_own_keep_a_function_private() {
        let name = |f: &mut Function, c: Const| {
            f.blocks[0].stmts.push(Stmt::Assign(
                Place::local(Local(1)),
                Rvalue::Use(Operand::Const(c, Ty::Ptr)),
            ));
        };
        let mut takes = calling("_V3stdN5takes", &[]);
        name(&mut takes, Const::Func(FuncId(1)));
        let of = symbols(vec![takes, calling("_V3stdN1f", &[])]);
        assert_eq!(of[1], "_V3stdN1f");
        let mut writes = calling("_V3stdN6writes", &[]);
        name(&mut writes, Const::Static(StaticId(0)));
        let p = named(
            vir::Program {
                funcs: vec![
                    calling("_V3stdN1f", &[1]),
                    writes,
                    calling("_V3stdN1g", &[]),
                ],
                statics: vec![StaticData {
                    bytes: vec![0; 8],
                    align: 8,
                    mutable: Some(7),
                    ..StaticData::default()
                }],
                ..vir::Program::default()
            },
            None,
        );
        let shared: Vec<bool> = (p.funcs.iter())
            .map(|f| f.linkage == Linkage::Export)
            .collect();
        assert_eq!(shared, [false, false, true]);
    }
}
