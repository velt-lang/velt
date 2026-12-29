//! What a check of a program knows of std's functions without looking at their bodies (#2501).
//!
//! `velt check` of a program checked the body of every std function its code reaches, most of
//! them only to learn what the function throws. A check of all of std answers that once for every
//! program: [`make`] writes down, per function, what it throws, how it takes its parameters and
//! whether its body can matter to a program, and [`apply`] gives a check the answers. The driver
//! keeps them in a file ([`file`], veltc `driver/std_known.rs`): in a toolchain beside its
//! snapshot of std, and in the build cache.
//!
//! **What is known.** A function is *closed* when no program can change what it throws, *skips*
//! when a program can't tell whether its body was checked:
//!
//! - no program code is in what it runs: no call through an interface, an override, a function
//!   value or `any`, no iterator but an array's, a string's or a map's, no `await` of a value (a
//!   closed function's); nothing a value of its parameters holds is code of the program, and it
//!   starts no task and calls no function generated for the types it is called with (a skipping
//!   one's). A function that calls one it is given is as closed as what each call gives it
//!   ([`given`]);
//! - everything it calls is closed as well, and a class whose methods it calls is extended by no
//!   class of the program (asked per program, [`apply`]);
//! - to be skipped, it uses no module state, nor does what it calls: a function passed to `with`
//!   may not reach any, and `velt check` says so with the calls that lead there;
//! - what it calls is in modules its own module imports or every program loads, so a check that has
//!   the function has all of the sources its answers come from.
//!
//! The last leaves out what runs a hook of the language or a prelude module loaded on use. Whether
//! such a function is closed otherwise is an answer of its own, and the table names, per module,
//! the ones beyond its imports that those answers come from ([`StdKnown::beyond`]). A check uses
//! them ([`StdKnown::knowing_beyond`]) once the driver has compared those too.
//!
//! A function that isn't closed gives a check a first guess of what it throws (the hints of
//! `throws/hints.rs`), which the check then finds itself: a recursion needs no round of its own.
//!
//! **Objects that do more than hold their fields.** With a `Proxy`, an accessor in a record, a
//! property of `Object.defineProperty`, an object without a prototype, a read of `constructor` or
//! a global namespace, code of the program can run, or std's take another branch, wherever std
//! looks into an object. Such a program does without the bodies of the *plain* functions only
//! ([`file::PLAIN`]): they take texts, numbers and booleans, no array and no `this`, and nothing
//! they run has a value of a type that says too little of it (`any`, a record, an object type) or
//! is a generator, whose `yield` throws in a program that calls a generator's `throw`: that call,
//! too, leaves the plain functions.
//! `velt check` of a page rendered on the server, whose runtime makes proxies, is one.
//!
//! **When it is used.** By a check nothing lowers (`CheckOptions::check_only`), of a program that
//! changes nothing of std ([`apply::install`]), and only when every std module the check has is
//! the one the table was made from, by the hash of its contents. The driver compares them, those
//! demanded during the check too: one that differs is refused there, loaded up front, and the
//! check starts again without the table. The hooks a construct needs are lowering's to call, so
//! such a check demands none whose module, with all it imports, is the table's still
//! ([`apply::unneeded`]). The modules beyond them are compared as files, only for a
//! program with much of std (reading them costs a small one more than the bodies); one that
//! differs leaves the rest of the table in use. Anything else (no table, a damaged one, another
//! compiler's, an edited std) is a check that looks at every body, never an error. A build checks
//! every body it lowers, as before. `VELT_STD_KNOWN=off` turns it off.

mod apply;
mod file;
mod given;
mod make;
#[cfg(test)]
mod tests;
mod unit;

pub(crate) use apply::{
    gives_new, in_use, install, keeps_this, leave_out, modes, plan, refuse_proxy, skips, unneeded,
    unseen, Applied,
};
pub use file::{Made, StdKnown};
pub use make::take_made;
pub(crate) use make::{make, make_unit};
pub(crate) use unit::{plan_unit, settled, UnitKnown};

/// The key the tests write tables under.
#[cfg(test)]
const KEY_FOR_TESTS: [u8; 32] = [7; 32];

use crate::defs::FnInfo;
use crate::hir::PassMode;

/// What tells functions of one module at the same place apart (a declaration can give more than
/// one): the length and the ends of its name.
fn tag(name: &str) -> u32 {
    let b = name.as_bytes();
    let end = |i: Option<&u8>| u32::from(i.copied().unwrap_or(0));
    (b.len() as u32) << 16 | end(b.get(b.len() / 2)) << 8 | end(b.last())
}

/// How `f` takes `this` and its parameters, as text: a letter each, then which of them it changes
/// a part of and which are its own only because it reassigns them.
fn modes_text(f: &FnInfo<'_>) -> String {
    let letter = |m: PassMode| match m {
        PassMode::Copy => 'c',
        PassMode::Borrow => 'b',
        PassMode::BorrowMut => 'm',
        PassMode::Owned => 'o',
    };
    let this = f.this.as_ref().map_or('-', |t| letter(t.mode));
    let mut text: String = std::iter::once(this)
        .chain(f.params.iter().map(|p| letter(p.mode)))
        .collect();
    if f.modified_params != 0 || !f.soft_params.is_empty() {
        text.push_str(&format!(";{:x}", f.modified_params));
    }
    for p in &f.soft_params {
        text.push_str(&format!(";{p:x}"));
    }
    text
}

/// Gives `f` the modes of `text` ([`modes_text`]); false, and nothing changed, when they aren't a
/// function's with its parameters.
fn set_modes(f: &mut FnInfo<'_>, text: &str) -> bool {
    let mode = |c: char| match c {
        'c' => Some(PassMode::Copy),
        'b' => Some(PassMode::Borrow),
        'm' => Some(PassMode::BorrowMut),
        'o' => Some(PassMode::Owned),
        _ => None,
    };
    let mut parts = text.split(';');
    let mut letters = parts.next().unwrap_or_default().chars();
    let this = letters.next();
    let params: Option<Vec<PassMode>> = letters.map(mode).collect();
    let numbers: Result<Vec<u64>, _> = parts.map(|p| u64::from_str_radix(p, 16)).collect();
    let (Some(this), Some(params), Ok(numbers)) = (this, params, numbers) else {
        return false;
    };
    if params.len() != f.params.len() || f.this.is_some() != mode(this).is_some() {
        return false;
    }
    if let (Some(t), Some(m)) = (&mut f.this, mode(this)) {
        t.mode = m;
    }
    for (p, m) in f.params.iter_mut().zip(params) {
        p.mode = m;
    }
    f.modified_params = numbers.first().copied().unwrap_or(0);
    f.soft_params = numbers.iter().skip(1).map(|&n| n as usize).collect();
    true
}
