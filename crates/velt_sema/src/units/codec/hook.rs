//! Tests' hook into a check by units (`crate::units`): while a [`Hook`] is installed ([`with`]),
//! a check with `CheckOptions::units` shows std's frozen unit to the hook as the app's stage
//! starts. Only checks with `units` set consult it, and only these tests set it; the tests that
//! install a hook take turns.

use std::sync::Mutex;

use crate::ctx::Ctx;

/// Called with std's frozen unit as std's stage ends.
pub(crate) type Inspect = Box<dyn FnMut(&Ctx<'_>) + Send>;

pub(crate) struct Hook {
    pub(crate) inspect: Option<Inspect>,
    /// Check std's unit as for a program with each fact a body asks for (`units::asked`).
    pub(crate) program_facts: bool,
}

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

/// Taken by each test that installs a hook, for its whole run.
static TURN: Mutex<()> = Mutex::new(());

/// `f`, with `hook` installed.
pub(crate) fn with<T>(hook: Hook, f: impl FnOnce() -> T) -> T {
    let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
    struct Uninstall;
    impl Drop for Uninstall {
        fn drop(&mut self) {
            *HOOK.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }
    *HOOK.lock().unwrap_or_else(|p| p.into_inner()) = Some(hook);
    let _uninstall = Uninstall;
    f()
}

/// Show std's frozen unit `cx` to the hook installed, if any.
pub(crate) fn std_unit(cx: &Ctx<'_>) {
    // The callback runs without the lock held (it may check a program itself), and goes back
    // into the hook it came from if that one is still installed.
    let lock = || HOOK.lock().unwrap_or_else(|p| p.into_inner());
    let taken = lock().as_mut().and_then(|h| h.inspect.take());
    let Some(mut inspect) = taken else {
        return;
    };
    inspect(cx);
    if let Some(h) = lock().as_mut() {
        h.inspect.get_or_insert(inspect);
    }
}

/// Does the hook installed ask for [`Hook::program_facts`]?
pub(crate) fn program_facts() -> bool {
    let hook = HOOK.lock().unwrap_or_else(|p| p.into_inner());
    hook.as_ref().is_some_and(|h| h.program_facts)
}

/// With [`Hook::program_facts`], has std's stage hold what a program freezes, hides and adds: types
/// and keys that std's bodies write, list and read.
pub(crate) fn assume_facts(cx: &mut Ctx) {
    if cx.units_stage != crate::units::Stage::Std || !program_facts() {
        return;
    }
    let named = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let frozen = [
        "string[]",
        "number[]",
        "u8[]",
        "Headers",
        "URL",
        "ArgParser",
    ];
    cx.objects.frozen_keys.extend(named(&frozen));
    cx.objects.hidden = Some(named(&["[Symbol.toStringTag]"]).into_iter().collect());
    let added = named(&["name", "value", "message", "length"]);
    (cx.objects.brands.added).extend(added.into_iter().map(|k| (0, k)));
}

/// Does std's stage take a value of any body for one that may be a proxy, and answer that `Proxy`
/// isn't loaded where the question isn't asked by [`crate::units::asked::Question::Proxy`]?
pub(crate) fn proxies(cx: &Ctx) -> bool {
    cx.units_stage == crate::units::Stage::Std && program_facts()
}
