//! What the walk finds in each of std's definitions, kept in std's unit ([`Ctx::std_walks`],
//! #2943): the walk of a check by units over the std code a program reaches adds what is kept and
//! doesn't read the bodies, which decodes them.
//!
//! What is kept is what [`super::walk::walk_code`] found when std's stage ended, and only where it
//! finds the same in every program ([`Walk::of_every_program`]): a definition whose walk leaves
//! code out until live code asks for it (`stdUsed`, an overload set's function) is read as in a
//! whole-program check, as is one whose body is the program's to check again (`units::glue`).
//! `VELT_UNITS_KEPT_CHECK=1` walks the body as well and compares.

use std::sync::OnceLock;

use super::walk::{walk_code, Leaves};
use super::Walk;
use crate::ctx::{Ctx, DefTable};
use crate::hir::DefId;

/// The walks of the definitions of `cx`, std's unit as its stage ends.
pub(crate) fn walks(cx: &Ctx) -> DefTable<Option<Walk>> {
    let none = Default::default();
    (0..cx.info.len())
        .map(|i| {
            let mut w = Walk::default();
            let leaves = Leaves {
                sets: Some(cx),
                noted: &none,
                every: false,
            };
            let walked = walk_code(cx, DefId(i as u32), leaves, &mut w);
            w.last_type = None;
            (walked && w.of_every_program()).then_some(w)
        })
        .collect::<Vec<_>>()
        .into()
}

/// What is kept of `d`, a definition of std's unit whose code and record are still the unit's.
pub(super) fn kept<'a>(cx: &'a Ctx, d: DefId) -> Option<&'a Walk> {
    let i = d.0 as usize;
    let kept = i < cx.std_walks.len() && cx.defs.is_frozen(i) && cx.info.is_frozen(i);
    cx.std_walks.get(i).filter(|_| kept)?.as_ref()
}

/// `VELT_UNITS_KEPT_CHECK`: what std's unit keeps of its definitions' code is compared with what
/// reading the code finds.
pub(crate) fn kept_check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_UNITS_KEPT_CHECK").is_some_and(|v| v != "0"))
}

/// With `VELT_UNITS_KEPT_CHECK`: the walk of `d`'s body with `leaves` finds what is `kept`.
pub(super) fn compare(cx: &Ctx, d: DefId, leaves: Leaves, kept: &Walk) {
    if !kept_check() {
        return;
    }
    let mut w = Walk::default();
    let walked = walk_code(cx, d, leaves, &mut w);
    w.last_type = None;
    assert!(
        walked && w == *kept,
        "ICE: the walk kept of std's definition {} ({:?}) is not its body's:\n{kept:?}\n{w:?}",
        d.0,
        super::constructs::def_name(cx, d)
    );
}

impl Walk {
    /// Does a walk of the same code find this whatever the program: did it leave nothing out,
    /// and meet nothing of the program's?
    fn of_every_program(&self) -> bool {
        self.std_guarded.is_empty()
            && self.sets_left.is_empty()
            && !self.set_read
            && self.stub_calls.is_empty()
    }

    /// Adds what the walk of one more definition found.
    pub(super) fn add(&mut self, one: &Walk) {
        let Walk {
            promises,
            refs,
            types,
            texts,
            conversions,
            into_any,
            any_written,
            captured,
            formats,
            prints_float,
            hidden,
            prints,
            thrown,
            ifaces,
            kinds,
            generators,
            async_host,
            host_text,
            constructs,
            tasks,
            module_state,
            stub_calls,
            std_noted,
            std_guarded,
            targs,
            exports,
            given,
            sets_left,
            set_read,
            // Of the walk itself, not of what it found.
            program: _,
            asked_records: _,
            fn_address: _,
            last_type: _,
        } = one;
        self.promises |= promises;
        self.refs.extend(refs);
        self.types.extend(types);
        self.texts.extend(texts);
        self.conversions.extend(conversions);
        self.into_any.extend(into_any);
        self.any_written.extend(any_written.iter().cloned());
        self.captured.extend(captured);
        self.formats.extend(formats);
        self.prints_float |= prints_float;
        self.hidden |= hidden;
        self.prints.extend(prints);
        self.thrown.extend(thrown);
        self.ifaces.extend(ifaces);
        self.kinds |= kinds;
        self.generators[0] |= generators[0];
        self.generators[1] |= generators[1];
        self.async_host |= async_host;
        self.host_text |= host_text;
        self.constructs |= constructs;
        self.tasks |= tasks;
        self.module_state |= module_state;
        self.stub_calls.extend(stub_calls);
        self.std_noted.extend(std_noted.iter().cloned());
        self.std_guarded.extend(std_guarded.iter().cloned());
        self.targs.extend(targs);
        self.exports.extend(exports);
        self.given.extend(given);
        self.sets_left.extend(sets_left);
        self.set_read |= set_read;
        self.last_type = None;
    }
}
