//! Unit tests on hand-built VIR: the release of the string a new object's field held before is
//! decided when that string is known, and stays when anything could have changed it; each program
//! runs in the interpreter before and after.

use super::*;
use crate::interp::{Host, Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::Ty::*;
use velt_vir::vir::{AggId, BinOp, BlockId, ExternFn, ExternId, Program};

/// A heap, and a count of the strings released.
struct Heap;

impl Host for Heap {
    fn call(&mut self, ext: &ExternFn, args: &[u64], mem: &mut Memory) -> Result<u64, Trap> {
        match ext.symbol.as_str() {
            "velt_heap_alloc" => mem.alloc_heap(args[0], args[1]),
            _ => Ok(0),
        }
    }
}

struct Env {
    pb: ProgramBuilder,
    alloc: ExternId,
    /// `keep(ptr)`: the pointer escapes.
    keep: ExternId,
    drop: ExternId,
    /// A string's three words; above 0, the last is the block it owns.
    text: AggId,
    /// `{ vtable: ptr, name: text }`
    object: AggId,
    /// `{ ptr }`
    holder: AggId,
}

fn env() -> Env {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_heap_alloc", &[U64, U64], Ptr, false);
    pb.ext("velt_heap_free", &[Ptr, U64, U64], Unit, false);
    let keep = pb.ext("keep", &[Ptr], Unit, false);
    let drop = pb.ext("drop", &[Ptr], Unit, false);
    let text = pb.agg("text", 24, 8, &[(U64, 0), (U64, 8), (U64, 16)]);
    let object = pb.agg("object", 32, 8, &[(Ptr, 0), (Agg(text), 8)]);
    let holder = pb.agg("holder", 8, 8, &[(Ptr, 0)]);
    Env {
        pb,
        alloc,
        keep,
        drop,
        text,
        object,
        holder,
    }
}

impl Env {
    fn name(&self, p: Local) -> Place {
        Place {
            local: p,
            proj: [Proj::Deref(Agg(self.object)), Proj::Field(1)].into(),
        }
    }

    /// `p.name = { 7, 7, tag }`
    fn set_name(&self, fb: &mut FuncBuilder, b: BlockId, p: Local, tag: Operand) {
        let words = vec![int(7, U64), int(7, U64), tag];
        fb.push(
            b,
            Stmt::Assign(self.name(p), Rvalue::Aggregate(self.text, words)),
        );
    }

    /// `old = p.name; p.name = { 7, 7, 0 }; between(&old); r = old.tag > 0; if (r) drop(&old)`;
    /// `r` and the continuation.
    fn replace_name(
        &self,
        fb: &mut FuncBuilder,
        b: BlockId,
        p: Local,
        between: impl FnOnce(&mut FuncBuilder, BlockId, Local),
    ) -> (BlockId, Local) {
        let (old, q) = (fb.local(Agg(self.text)), fb.local(Ptr));
        let (tag, owns) = (fb.local(I64), fb.local(Bool));
        fb.assign(b, old, Rvalue::Use(copy_place(self.name(p))));
        self.set_name(fb, b, p, int(0, U64));
        fb.assign(b, q, Rvalue::AddrOf(Place::local(old)));
        between(fb, b, q);
        let word = Place {
            local: old,
            proj: [Proj::Field(2)].into(),
        };
        fb.assign(b, tag, Rvalue::Cast(copy_place(word), I64));
        fb.assign(b, owns, bin(BinOp::Gt, copy_local(tag), int(0, I64)));
        let (then, end) = (fb.block(), fb.block());
        fb.branch(b, owns, then, end);
        let after = fb.call(then, Callee::Extern(self.drop), vec![copy_local(q)], None);
        fb.goto(after, end);
        (end, owns)
    }
}

/// `main(n)`: `p = new object` (zeroed), `body(p, n)`, which gives the block it ends in and the
/// bool to return.
fn program(
    body: impl FnOnce(&Env, &mut FuncBuilder, BlockId, Local, Operand) -> (BlockId, Local),
) -> Program {
    let mut env = env();
    let mut fb = FuncBuilder::export("main", &[U64], Bool);
    let (n, p) = (copy_local(fb.param(0)), fb.local(Ptr));
    let b = fb.block();
    let args = vec![int(32, U64), int(8, U64)];
    let b = fb.call(b, Callee::Extern(env.alloc), args, Some(p));
    fb.push(
        b,
        Stmt::MemSet {
            dst: copy_local(p),
            byte: int(0, U8),
            len: int(32, U64),
        },
    );
    let (b, r) = body(&env, &mut fb, b, p, n);
    fb.ret(b, copy_local(r));
    env.pb.add(fb.finish());
    env.pb.finish()
}

/// Runs the pass and the folding after it on `main`, twice, as the rounds do; how many calls of
/// `drop` are left. The program returns the same before and after.
fn drops_left(original: &Program) -> usize {
    let mut p = original.clone();
    let main = p.funcs.len() - 1;
    let (aggs, allocator) = (p.aggs.clone(), Allocator::find(&p, &[]));
    let signatures = crate::callgraph::signatures(&p);
    let fold = crate::constfold::Program::of(&signatures);
    for _ in 0..2 {
        run(&aggs, allocator, &mut p.funcs[main]);
        crate::constfold::run(&fold, &mut p.funcs[main]);
        crate::dce::run(&aggs, &mut p.funcs[main]);
        crate::simplify_cfg::run(&mut p.funcs[main]);
    }
    assert_valid(&p);
    let result = |p: &Program, n| {
        Interp::new(p, Heap)
            .call_symbol("main", &[n])
            .expect("runs")
    };
    for n in [0, 1, 9] {
        assert_eq!(result(original, n), result(&p, n), "n = {n}\n{p}");
    }
    let drop = p.externs.iter().position(|e| e.symbol == "drop");
    (p.funcs[main].blocks.iter())
        .filter(|b| {
            matches!(&b.term, Terminator::Call { callee: Callee::Extern(e), .. }
                if Some(e.0 as usize) == drop)
        })
        .count()
}

#[test]
fn the_zero_of_the_fill_owns_nothing() {
    let p = program(|env, fb, b, p, _| env.replace_name(fb, b, p, |_, _, _| {}));
    assert_eq!(drops_left(&p), 0);
}

#[test]
fn a_literal_an_earlier_initializer_stored_owns_nothing() {
    let p = program(|env, fb, b, p, _| {
        let (b, _) = env.replace_name(fb, b, p, |_, _, _| {});
        env.replace_name(fb, b, p, |_, _, _| {})
    });
    assert_eq!(drops_left(&p), 0);
}

#[test]
fn a_string_known_only_at_run_time_is_released() {
    let p = program(|env, fb, b, p, n| {
        env.set_name(fb, b, p, n);
        env.replace_name(fb, b, p, |_, _, _| {})
    });
    assert_eq!(drops_left(&p), 1);
}

#[test]
fn a_word_stored_over_the_fill_is_not_zero() {
    let p = program(|env, fb, b, p, n| {
        let mut tag = env.name(p);
        tag.proj.push(Proj::Field(2));
        fb.push(b, Stmt::Assign(tag, Rvalue::Use(n)));
        env.replace_name(fb, b, p, |_, _, _| {})
    });
    assert_eq!(drops_left(&p), 1);
}

#[test]
fn an_object_that_escaped_is_unknown() {
    let p = program(|env, fb, b, p, _| {
        let b = fb.call(b, Callee::Extern(env.keep), vec![copy_local(p)], None);
        env.replace_name(fb, b, p, |_, _, _| {})
    });
    assert_eq!(drops_left(&p), 1);
}

#[test]
fn a_copy_changed_through_its_address_is_unknown() {
    // `*(&old + 16) = n` between the copy and the test.
    let p = program(|env, fb, b, p, n| {
        env.replace_name(fb, b, p, |fb, b, q| {
            let word = fb.local(Ptr);
            fb.assign(b, word, bin(BinOp::PtrAdd, copy_local(q), int(16, I64)));
            fb.push(b, Stmt::Assign(deref(word, U64), Rvalue::Use(n)));
        })
    });
    assert_eq!(drops_left(&p), 1);
}

#[test]
fn a_copy_changed_through_a_pointer_a_local_struct_holds_is_unknown() {
    // `h = { &old }; *(h.0) = { 7, 7, n }` between the copy and the test.
    let p = program(|env, fb, b, p, n| {
        env.replace_name(fb, b, p, |fb, b, q| {
            let h = fb.local(Agg(env.holder));
            fb.assign(b, h, Rvalue::Aggregate(env.holder, vec![copy_local(q)]));
            let at = Place {
                local: h,
                proj: [Proj::Field(0), Proj::Deref(Agg(env.text))].into(),
            };
            let words = vec![int(7, U64), int(7, U64), n];
            fb.push(b, Stmt::Assign(at, Rvalue::Aggregate(env.text, words)));
        })
    });
    assert_eq!(drops_left(&p), 1);
}

#[test]
fn a_copy_changed_through_a_pointer_the_object_holds_is_unknown() {
    // `p.vtable = &old; *(p.vtable) = { 7, 7, n }` between the copy and the test.
    let p = program(|env, fb, b, p, n| {
        env.replace_name(fb, b, p, |fb, b, q| {
            let mut at = Place {
                local: p,
                proj: [Proj::Deref(Agg(env.object)), Proj::Field(0)].into(),
            };
            fb.push(b, Stmt::Assign(at.clone(), Rvalue::Use(copy_local(q))));
            at.proj.push(Proj::Deref(Agg(env.text)));
            let words = vec![int(7, U64), int(7, U64), n];
            fb.push(b, Stmt::Assign(at, Rvalue::Aggregate(env.text, words)));
        })
    });
    assert_eq!(drops_left(&p), 1);
}
