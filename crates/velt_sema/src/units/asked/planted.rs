//! A fault to plant in a debug compiler: `VELT_UNITS_UNHEARD=<question>` takes the unit's answer to
//! that [`Question`] for every program's, so its bodies aren't checked again for it. A test of a
//! question has a program that comes out wrong then (`veltc/tests/units_questions.rs`): without one,
//! nobody would notice a line of `Question::changed` that is wrong.
//! `VELT_UNITS_UNHEARD=?` changes nothing and says which functions of the unit asked each question,
//! and which of them the program answers otherwise.

use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};

use super::Question;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// The question's name, without what it is of.
fn name(q: Question) -> String {
    let shown = format!("{q:?}");
    let end = shown.find('(').unwrap_or(shown.len());
    shown[..end].to_string()
}

/// With `?`: the functions of the unit that asked each question.
pub(super) fn say_asked(cx: &Ctx) {
    static SAID: OnceLock<()> = OnceLock::new();
    if std::env::var("VELT_UNITS_UNHEARD").ok().as_deref() != Some("?") || SAID.set(()).is_err() {
        return;
    }
    for (d, qs) in &cx.unit_sums.asked {
        let of = cx.try_fn(*d).map_or("?", |f| f.name.as_str());
        for q in qs {
            let what = match q {
                Question::Subclasses(c) => cx.adt(*c).map(|a| a.name.clone()),
                Question::Implementers(i) => cx.iface(*i).map(|i| i.name.clone()),
                Question::Facts(bits) => Some(format!("{bits:#x}")),
                _ => None,
            };
            let what = what.map_or(String::new(), |w| format!(" {w}"));
            eprintln!("units: asked: {}{what}: {of}", name(*q));
        }
    }
}

/// Function `d` of the unit asked `q`, which the program answers otherwise: is that to go unheard?
pub(super) fn unheard(q: Question, cx: &Ctx, d: DefId) -> bool {
    static PLANTED: OnceLock<Option<String>> = OnceLock::new();
    static SAID: Mutex<BTreeSet<(String, DefId)>> = Mutex::new(BTreeSet::new());
    let planted = PLANTED.get_or_init(|| std::env::var("VELT_UNITS_UNHEARD").ok());
    let Some(planted) = planted else {
        return false;
    };
    let name = name(q);
    if planted == "?" {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.insert((name.clone(), d)) {
            let of = cx.try_fn(d).map_or("?", |f| f.name.as_str());
            eprintln!("units: answered otherwise: {name}: {of}");
        }
        return false;
    }
    *planted == name
}
