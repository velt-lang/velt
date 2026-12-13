//! Tests that each rule of the analysis is needed: release glue only, uses through pointers
//! into the object, and the runtime functions taken as freeing nothing.

use super::*;

#[test]
fn a_member_address_handed_to_a_function_that_is_not_glue_keeps_the_count() {
    // The same with `release_db(&v)`, a Velt function with glue's body that is not drop glue:
    // only glue is known to be the release, so the address taken counts as escaping.
    let mut k = kit();
    let other = release_fn(&mut k, "release_db");
    assert_eq!(released_through(k, other, false), (false, true));
}

#[test]
fn a_value_read_out_of_the_object_and_used_after_a_freeing_call_keeps_the_count() {
    // `r = this.data; r.count++; o = r.first; [freeing(this)]; y = o.len; release r; return y`:
    // `o` has no reference of its own, and the last thing keeping it is `r`'s (`for (const [o, n]
    // of pairs)`). Its count of its own (`shared`) needs nothing from `r`.
    for (free, shared, borrows) in [
        (false, false, true),
        (true, false, false),
        (true, true, true),
    ] {
        let mut k = kit();
        let mut fb = FuncBuilder::export("f", &[Ty::Ptr], Ty::U64);
        let this = fb.param(0);
        let [o, y, q3, n3] = [Ty::Ptr, Ty::U64, Ty::Ptr, Ty::U64].map(|t| fb.local(t));
        let mut b = fb.block();
        let (r, q) = share(&mut fb, b, field_of(this, k.obj, 0));
        fb.assign(b, o, Rvalue::Use(copy_place(field_of(r, k.arr, 0))));
        if shared {
            fb.assign(b, q3, bin(BinOp::PtrAdd, copy_local(o), int(-8, Ty::I64)));
            fb.assign(
                b,
                n3,
                bin(BinOp::Add, copy_place(count(q3)), int(1, Ty::U64)),
            );
            fb.push(b, Stmt::Assign(count(q3), Rvalue::Use(copy_local(n3))));
        }
        if free {
            b = fb.call(b, Callee::Func(k.freeing), vec![copy_local(this)], None);
        }
        fb.assign(b, y, Rvalue::Use(copy_place(field_of(o, k.arr, 1))));
        let (exit, q2) = release(&mut fb, b, r, k.free);
        let exit = match shared {
            true => release(&mut fb, exit, o, k.free).0,
            false => exit,
        };
        fb.ret(exit, copy_local(y));
        let f = k.pb.add(fb.finish());
        let p = k.pb.finish();
        assert_eq!(
            decide(p, f, &[[q, q2]]),
            vec![borrows],
            "free {free} shared {shared}"
        );
    }
}

#[test]
fn a_string_word_read_out_of_the_object_and_used_after_a_freeing_call_keeps_the_count() {
    // `r = this.data; r.count++; w = r.name.data; [freeing(this)]; y = w; release r; return y`:
    // the data word of a string stored inline is the object's to keep alive. A word of the object
    // itself (`r.len`) is a number, read once and done with.
    for (free, inline, borrows) in [
        (false, true, true),
        (true, true, false),
        (true, false, true),
    ] {
        let mut k = kit();
        let name = k.pb.agg(
            "string",
            24,
            8,
            &[(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)],
        );
        let row = k.pb.agg("Row", 32, 8, &[(Ty::Agg(name), 0), (Ty::F64, 24)]);
        let mut fb = FuncBuilder::export("f", &[Ty::Ptr], Ty::U64);
        let this = fb.param(0);
        let [w, y] = [Ty::U64, Ty::U64].map(|t| fb.local(t));
        let mut b = fb.block();
        let (r, q) = share(&mut fb, b, field_of(this, k.obj, 0));
        let read = match inline {
            true => Place {
                local: r,
                proj: vec![Proj::Deref(Ty::Agg(row)), Proj::Field(0), Proj::Field(1)],
            },
            false => field_of(r, k.arr, 1),
        };
        fb.assign(b, w, Rvalue::Use(copy_place(read)));
        if free {
            b = fb.call(b, Callee::Func(k.freeing), vec![copy_local(this)], None);
        }
        fb.assign(b, y, Rvalue::Use(copy_local(w)));
        let (exit, q2) = release(&mut fb, b, r, k.free);
        fb.ret(exit, copy_local(y));
        let f = k.pb.add(fb.finish());
        let p = k.pb.finish();
        assert_eq!(
            decide(p, f, &[[q, q2]]),
            vec![borrows],
            "free {free} inline {inline}"
        );
    }
}

#[test]
fn a_pointer_into_the_object_read_after_a_freeing_call_keeps_the_count() {
    // `r = this.data; r.count++; ip = &r.len; [freeing(this)]; y = *ip; release r; return y`:
    // the read through `ip` is a use of the object, so a call that may free before it keeps
    // the count.
    for (free, write, borrows) in [
        (false, false, true),
        (true, false, false),
        (false, true, true),
        (true, true, false),
    ] {
        let mut k = kit();
        let mut fb = FuncBuilder::export("f", &[Ty::Ptr], Ty::U64);
        let this = fb.param(0);
        let [ip, y] = [Ty::Ptr, Ty::U64].map(|t| fb.local(t));
        let mut b = fb.block();
        let (r, q) = share(&mut fb, b, field_of(this, k.obj, 0));
        fb.assign(b, ip, Rvalue::AddrOf(field_of(r, k.arr, 1)));
        if free {
            b = fb.call(b, Callee::Func(k.freeing), vec![copy_local(this)], None);
        }
        if write {
            fb.push(
                b,
                Stmt::Assign(deref(ip, Ty::U64), Rvalue::Use(int(5, Ty::U64))),
            );
            fb.assign(b, y, Rvalue::Use(int(0, Ty::U64)));
        } else {
            fb.assign(b, y, Rvalue::Use(copy_place(deref(ip, Ty::U64))));
        }
        let (exit, q2) = release(&mut fb, b, r, k.free);
        fb.ret(exit, copy_local(y));
        let f = k.pb.add(fb.finish());
        let p = k.pb.finish();
        assert_eq!(
            decide(p, f, &[[q, q2]]),
            [borrows],
            "free: {free}, write: {write}"
        );
    }
}

/// How a path that stores the object elsewhere ends.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ends {
    /// `panic()`, with nothing to clean up.
    Panics,
    /// A call that unwinds to a pad, which releases nothing of the family's.
    Unwinds,
    /// The same, the pad releasing the copy: nothing was stored.
    UnwindsReleasing,
}

/// `r = this.data; r.count++; if (go) { other.data = this.data; … } else { x = r.len; release r;
/// return x }`, the first path ending as `ends` says: whether the increment and the release are
/// gone. `catches`: the program has cleanup pads. `returns` false leaves the second path out.
fn ended(ends: Ends, catches: bool, returns: bool) -> bool {
    let mut k = kit();
    let resume = catches.then(|| k.pb.ext("velt_eh_resume", &[], Ty::Unit, true));
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::Ptr, Ty::Bool], Ty::U64);
    let (this, other, go) = (fb.param(0), fb.param(1), fb.param(2));
    let [b, away, on, dead] = [fb.block(), fb.block(), fb.block(), fb.block()];
    let (r, q) = share(&mut fb, b, field_of(this, k.obj, 0));
    fb.term(dead, Terminator::Unreachable);
    if returns {
        fb.branch(b, go, away, on);
    } else {
        fb.goto(b, away);
    }
    if ends != Ends::UnwindsReleasing {
        // A value read beside the family's, as lowering's copy of a closure is: not a member.
        let stored = fb.local(Ty::Ptr);
        let field = field_of(this, k.obj, 0);
        fb.assign(away, stored, Rvalue::Use(copy_place(field)));
        let to = field_of(other, k.obj, 0);
        fb.push(away, Stmt::Assign(to, Rvalue::Use(copy_local(stored))));
    }
    let mut qs = vec![q];
    let pad = (ends != Ends::Panics).then(|| {
        let mut pad = fb.block();
        let first = pad;
        if ends == Ends::UnwindsReleasing {
            let (next, q2) = release(&mut fb, pad, r, k.free);
            pad = next;
            qs.push(q2);
        }
        let resume = resume.expect("a pad in a program that catches");
        fb.term(
            pad,
            Terminator::Call {
                callee: Callee::Extern(resume),
                args: vec![],
                dest: None,
                next: dead,
                unwind: None,
            },
        );
        first
    });
    fb.term(
        away,
        Terminator::Call {
            callee: Callee::Func(k.stuck),
            args: vec![copy_local(other)],
            dest: None,
            next: dead,
            unwind: pad,
        },
    );
    let x = read_len(&mut fb, &k, on, r);
    let (exit, q2) = release(&mut fb, on, r, k.free);
    fb.ret(exit, copy_local(x));
    if returns {
        qs.push(q2);
    }
    let mut pb = k.pb;
    let f = pb.add(fb.finish());
    let mut p = pb.finish();
    run(&mut p);
    assert_valid(&p);
    let stores = (p.funcs[f.0 as usize].blocks.iter().flat_map(|b| &b.stmts))
        .filter(
            |s| matches!(s, Stmt::Assign(d, _) if count_word(d).is_some_and(|q| qs.contains(&q))),
        )
        .count();
    assert!(
        stores == 0 || stores == qs.len(),
        "{stores} of {}",
        qs.len()
    );
    stores == 0
}

#[test]
fn a_reference_a_path_that_never_returns_gives_to_memory_keeps_its_count() {
    // What the path stored is read again once the panic is caught, and then released (the
    // function may have no return at all: `held.f = f; panic(…)`).
    for returns in [true, false] {
        assert!(!ended(Ends::Panics, true, returns), "returns: {returns}");
        assert!(!ended(Ends::Unwinds, true, returns), "returns: {returns}");
        assert!(
            ended(Ends::UnwindsReleasing, true, returns),
            "returns: {returns}"
        );
    }
    // With no catch the program ends there, and no reference is given back any more: the copy
    // borrows on the path that returns. A family with no release at all never does.
    assert!(ended(Ends::Panics, false, true));
    assert!(!ended(Ends::Panics, false, false));
}

/// A branch to where nothing goes (a `switch`'s no case, lowered to an empty block ending in
/// `Unreachable`) is no way out with the reference, in a program that catches either; one with
/// something before its end is (a panic's path).
#[test]
fn a_branch_to_the_impossible_is_not_a_path_that_never_returns() {
    for (runs, borrows) in [(false, true), (true, false)] {
        let mut k = kit();
        k.pb.ext("velt_eh_resume", &[], Ty::Unit, true);
        let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::Ptr, Ty::Bool], Ty::U64);
        let (this, other, go) = (fb.param(0), fb.param(1), fb.param(2));
        let [b, on, dead] = [fb.block(), fb.block(), fb.block()];
        let (r, q) = share(&mut fb, b, field_of(this, k.obj, 0));
        fb.branch(b, go, dead, on);
        if runs {
            fb.push(
                dead,
                Stmt::Assign(
                    field_of(other, k.obj, 0),
                    Rvalue::Use(copy_place(field_of(this, k.obj, 0))),
                ),
            );
        }
        fb.term(dead, Terminator::Unreachable);
        let x = read_len(&mut fb, &k, on, r);
        let (exit, q2) = release(&mut fb, on, r, k.free);
        fb.ret(exit, copy_local(x));
        let f = k.pb.add(fb.finish());
        let p = k.pb.finish();
        assert_eq!(decide(p, f, &[[q, q2]]), vec![borrows], "runs {runs}");
    }
}

/// Every runtime function taken as freeing no counted object is a real runtime export
/// (velt_rt_wasm's; a native program's calls of them go to std's heap hooks): a rename cannot
/// leave a stale name in the safe set while the new name is taken as freeing, nor move a freeing
/// function into it unnoticed.
#[test]
fn every_function_taken_as_freeing_nothing_is_a_runtime_export() {
    fn sources(dir: &std::path::Path, out: &mut String) {
        for e in std::fs::read_dir(dir).expect("velt_rt sources").flatten() {
            let path = e.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                out.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    let mut rt = String::new();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../velt_rt_wasm/src");
    sources(&dir, &mut rt);
    for name in NO_FREE {
        assert!(
            rt.contains(&format!("fn {name}(")),
            "`{name}` is not defined in velt_rt_wasm"
        );
    }
}
