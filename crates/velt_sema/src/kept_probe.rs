//! A reload's question to the source rewrites and scans of an edited program (`crate::kept`): what
//! they find, by the very steps a check begins with (`check_timed`, stopped after them).

use std::cell::RefCell;

use crate::kept_reload::Facts;
use crate::nested_closures::ClosureGroup;
use crate::SourceModule;

thread_local! {
    /// A reload's question for `check_timed` (`probe`): the modules it wants as the source
    /// rewrites leave them.
    static PROBE: RefCell<Option<Vec<usize>>> = const { RefCell::new(None) };
    /// The answer.
    static PROBED: RefCell<Option<Probed>> = const { RefCell::new(None) };
}

/// Does `check_timed` need what the source rewrites and scans find (`Facts`): for a check that
/// keeps itself, or a reload's probe?
pub(crate) fn wants_facts(input: &[SourceModule]) -> bool {
    crate::kept::wanted(input) || PROBE.with(|p| p.borrow().is_some())
}

/// What the source rewrites and scans find of an edited program.
pub(crate) struct Probed {
    pub facts: std::sync::Arc<Facts>,
    /// The modules asked for, rewritten.
    pub modules: Vec<(usize, SourceModule)>,
    /// The functions that call themselves or each other, with their code; `None`: as they were.
    pub groups: Option<Vec<ClosureGroup>>,
}

#[cfg(debug_assertions)]
impl Probed {
    /// What is another in `other`, besides what the edited modules alone have: `None`, nothing.
    pub(crate) fn differs(&self, other: &Probed) -> Option<String> {
        let edited = |i: &usize| other.modules.iter().any(|(m, _)| m == i);
        let (a, b) = (&self.facts, &other.facts);
        if a.rest != b.rest || a.modules.len() != b.modules.len() {
            let which = a.rest.iter().zip(&b.rest).position(|(a, b)| a != b);
            return Some(format!("what they find of the program: {which:?}"));
        }
        let differs = |i: &usize| !edited(i) && a.modules[*i] != b.modules[*i];
        if let Some(i) = (0..a.modules.len()).find(differs) {
            return Some(format!("what they find of module {i}"));
        }
        let encoded = |m: &SourceModule| velt_syntax::encode_module(&m.ast, m.file);
        let of = |(a, b): &(&(usize, SourceModule), &(usize, SourceModule))| {
            a.0 != b.0 || encoded(&a.1) != encoded(&b.1)
        };
        let (a, b) = self.modules.iter().zip(&other.modules).find(of)?;
        let items = a.1.ast.items.iter().zip(&b.1.ast.items);
        let of = |(a, b): &(_, _)| format!("{a:?}") != format!("{b:?}");
        let first = items.clone().find(of);
        Some(format!("module {}: {first:?}", a.0))
    }
}

/// Called by `check_timed` once the source rewrites and scans of `modules` are done: when a
/// reload probes (`probe`), records what they found and stops the check.
pub(crate) fn probed(
    facts: Option<&std::sync::Arc<Facts>>,
    modules: &[SourceModule],
    groups: &[ClosureGroup],
) -> bool {
    let Some(wanted) = PROBE.with(|p| p.borrow().clone()) else {
        return false;
    };
    let rewritten = |i: usize| modules.get(i).map(|m| (i, m.with_ast(m.ast.clone())));
    let found = facts.map(|facts| Probed {
        facts: facts.clone(),
        modules: wanted.into_iter().filter_map(rewritten).collect(),
        groups: Some(groups.to_vec()),
    });
    PROBED.with(|p| *p.borrow_mut() = found);
    true
}

/// What the source rewrites and scans find of `modules`, asked of the very rewrites a check
/// runs (`check_timed`, stopped after them), with the modules `wanted` as they leave them.
pub(crate) fn probe(
    modules: &[SourceModule],
    root: usize,
    opts: crate::CheckOptions,
    wanted: &[usize],
    scans: &std::sync::Mutex<crate::kept_scans::Scans>,
) -> Option<Probed> {
    /// Clears the question also when a rewrite panics.
    struct Asked;
    impl Drop for Asked {
        fn drop(&mut self) {
            PROBE.with(|p| *p.borrow_mut() = None);
        }
    }
    PROBE.with(|p| *p.borrow_mut() = Some(wanted.to_vec()));
    let asked = Asked;
    let ask = || {
        let _ = crate::check_timed(
            modules,
            root,
            opts,
            &[],
            None,
            None,
            crate::SEMA_STACK_BUDGET,
        );
        PROBED.with(|p| p.borrow_mut().take())
    };
    // (A reload that panicked left them out.)
    let mut scans = scans.lock().unwrap_or_else(|e| e.into_inner());
    let found = crate::kept_scans::with(&mut scans, ask);
    #[cfg(debug_assertions)]
    {
        let (kept, new) = (found.as_ref().map(|f| &f.facts), ask());
        assert!(
            kept == new.as_ref().map(|f| &f.facts),
            "ICE: a source scan kept of a module is not what the module has"
        );
    }
    drop(asked);
    found
}
