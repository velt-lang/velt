//! What the source rewrites and scans find in each module on its own, kept between the reloads of
//! one kept check (`crate::kept`): a reload runs them all over the edited program, and all but the
//! edited modules are the syntax trees the reload before had. A rewrite hands on the tree it made
//! for a module then, so the ones after it know that one again too.
//!
//! An answer is of a tree (`SourceModule::ast`, by address, which the answer keeps alive), of the
//! module's index, and of what the scan is told besides. It must be read off these and the
//! module's other fields alone, which a kept check's modules keep.

use std::any::Any;
use std::cell::RefCell;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use velt_syntax::ast;

use crate::SourceModule;

thread_local! {
    /// The answers of the reload asking on this thread (`crate::kept_probe`); a check of a whole
    /// program keeps none.
    static KEPT: RefCell<Option<Scans>> = const { RefCell::new(None) };
}

/// The answers kept.
#[derive(Default)]
pub(crate) struct Scans {
    kept: FxHashMap<(&'static str, usize), Answer>,
    /// Which reload this is: an answer it did not ask for goes.
    now: u64,
    found: usize,
}

struct Answer {
    of: Arc<ast::Module>,
    /// An `Arc<R>` and what it was told, of the scan's own types.
    told: Box<dyn Any + Send + Sync>,
    answer: Box<dyn Any + Send + Sync>,
    used: u64,
}

impl Scans {
    /// How many answers the last reload found kept.
    #[cfg(test)]
    pub(crate) fn found(&self) -> usize {
        self.found
    }
}

/// `f`, with the answers of `scans` for its scans; `scans` holds this one's after it.
pub(crate) fn with<T>(scans: &mut Scans, f: impl FnOnce() -> T) -> T {
    /// Takes them back also when `f` panics.
    struct Back<'a>(&'a mut Scans);
    impl Drop for Back<'_> {
        fn drop(&mut self) {
            if let Some(mut s) = KEPT.with(|k| k.borrow_mut().take()) {
                let now = s.now;
                s.kept.retain(|_, a| a.used == now);
                *self.0 = s;
            }
        }
    }
    let mut taken = std::mem::take(scans);
    taken.now += 1;
    taken.found = 0;
    KEPT.with(|k| *k.borrow_mut() = Some(taken));
    let _back = Back(scans);
    f()
}

/// `f` of each of `work`, a module with its index and what `f` is told of the others, in their order
/// and on several threads (`crate::par`): `what` names the scan, one name for one `f`. A reload asks
/// `f` only of the modules that are new to it.
pub(crate) fn map<K, R>(
    what: &'static str,
    work: &[(usize, &SourceModule, K)],
    f: impl Fn(&(usize, &SourceModule, K)) -> R + Sync,
) -> Vec<Arc<R>>
where
    K: PartialEq + Clone + Send + Sync + 'static,
    R: Send + Sync + 'static,
{
    map_while(what, work, |_| true, f)
}

/// [`map`], for a scan that says itself what it read of other modules: an answer is taken again
/// only while it `holds`.
pub(crate) fn map_while<K, R>(
    what: &'static str,
    work: &[(usize, &SourceModule, K)],
    holds: impl Fn(&R) -> bool,
    f: impl Fn(&(usize, &SourceModule, K)) -> R + Sync,
) -> Vec<Arc<R>>
where
    K: PartialEq + Clone + Send + Sync + 'static,
    R: Send + Sync + 'static,
{
    let weight =
        |w: &[&(usize, &SourceModule, K)]| crate::par::module_weight(w.iter().map(|w| w.1));
    let kept = |w: &(usize, &SourceModule, K)| {
        KEPT.with(|k| {
            let mut k = k.borrow_mut();
            let scans = k.as_mut()?;
            let a = scans.kept.get_mut(&(what, w.0))?;
            let same = Arc::ptr_eq(&a.of, &w.1.ast) && a.told.downcast_ref::<K>() == Some(&w.2);
            let answer = a.answer.downcast_ref::<Arc<R>>()?;
            let answer = Some(answer).filter(|a| same && holds(a))?.clone();
            a.used = scans.now;
            scans.found += 1;
            Some(answer)
        })
    };
    let mut out: Vec<Option<Arc<R>>> = work.iter().map(kept).collect();
    let new: Vec<&(usize, &SourceModule, K)> = (work.iter().zip(&out))
        .filter_map(|(w, o)| o.is_none().then_some(w))
        .collect();
    if std::env::var_os("VELT_SCANNED").is_some() && !new.is_empty() {
        let names: Vec<&str> = new.iter().take(4).map(|w| w.1.path.as_str()).collect();
        eprintln!("SCANNED {what}: {} of {}: {names:?}", new.len(), work.len());
    }
    let answers = crate::par::map(&new, weight(&new), |w| Arc::new(f(w)));
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        let Some(scans) = k.as_mut() else { return };
        for (w, r) in new.iter().zip(&answers) {
            let answer = Answer {
                of: w.1.ast.clone(),
                told: Box::new(w.2.clone()),
                answer: Box::new(r.clone()),
                used: scans.now,
            };
            scans.kept.insert((what, w.0), answer);
        }
    });
    let mut answers = answers.into_iter();
    for o in &mut out {
        if o.is_none() {
            *o = answers.next();
        }
    }
    out.into_iter()
        .map(|r| r.expect("ICE: a module left without its scan"))
        .collect()
}

/// [`map`] of all `modules`, whose scan is told nothing besides the module.
pub(crate) fn each<R: Send + Sync + 'static>(
    what: &'static str,
    modules: &[SourceModule],
    f: impl Fn(usize, &SourceModule) -> R + Sync,
) -> Vec<Arc<R>> {
    let work: Vec<_> = modules
        .iter()
        .enumerate()
        .map(|(i, m)| (i, m, ()))
        .collect();
    map(what, &work, |&(i, m, ())| f(i, m))
}

/// What a scan is told, known by its `Debug` text: for types that compare no other way.
#[derive(Clone)]
pub(crate) struct Told<T> {
    pub told: T,
    text: String,
}

impl<T: std::fmt::Debug> Told<T> {
    pub(crate) fn new(told: T) -> Told<T> {
        let text = format!("{told:?}");
        Told { told, text }
    }
}

impl<T> PartialEq for Told<T> {
    fn eq(&self, other: &Told<T>) -> bool {
        self.text == other.text
    }
}

/// `change` made to the trees of `modules` at the indices of `told`, in place, each with what it is
/// told: a reload hands on the tree it made of the same one, told the same, the last time.
pub(crate) fn change<T: std::fmt::Debug + Clone + Send + Sync + 'static>(
    what: &'static str,
    modules: &mut [SourceModule],
    told: Vec<(usize, T)>,
    change: impl Fn(&mut ast::Module, &T) + Sync,
) {
    let work: Vec<_> = (told.into_iter())
        .map(|(i, t)| (i, &modules[i], Told::new(t)))
        .collect();
    let made = map(what, &work, |(_, m, t)| {
        let mut ast = (*m.ast).clone();
        change(&mut ast, &t.told);
        m.with_ast(ast)
    });
    let at: Vec<usize> = work.iter().map(|w| w.0).collect();
    for (i, m) in at.into_iter().zip(made) {
        modules[i] = (*m).clone();
    }
}

/// `modules` with those a rewrite made another in their place, or `None` when it changed none.
pub(crate) fn rewritten<'a>(
    modules: &[SourceModule],
    made: impl Iterator<Item = Option<&'a SourceModule>> + Clone,
) -> Option<Vec<SourceModule>> {
    made.clone().any(|m| m.is_some()).then(|| {
        (modules.iter().zip(made))
            .map(|(was, now)| now.unwrap_or(was).clone())
            .collect()
    })
}

#[cfg(test)]
#[path = "kept_scans_tests.rs"]
mod tests;
