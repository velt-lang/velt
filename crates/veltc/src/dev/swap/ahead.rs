//! A version that was built and not taken in: overtaken by the next save (`settled`), or without a
//! library it needs. What the warm path keeps is that version's then, so the next save is compared
//! with it and changes only some of its functions; the running program still has the version before
//! it, and takes in what both changed.

use velt_codegen_cl::Edited;

/// What the version kept last changed of the running one. By default they are the same.
#[derive(Debug, Default)]
pub struct Ahead(Option<Changed>);

/// The functions of a version that differ from the running one's.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Changed {
    /// By index in the program, with what else of it is new; `None`: any of them may.
    pub functions: Option<velt_vir::Changed>,
    /// What the user edited, by name.
    pub edited: Edited,
}

fn add(all: &mut Vec<String>, more: Vec<String>) {
    let more: Vec<_> = more.into_iter().filter(|n| !all.contains(n)).collect();
    all.extend(more);
}

impl Ahead {
    /// Is the version kept last the running one?
    pub fn is_none(&self) -> bool {
        self.0.is_none()
    }

    /// `next`, which a save changed of the version kept last, with what that one changed.
    pub(super) fn with(&mut self, mut next: Changed) -> Changed {
        let Some(before) = self.0.take() else {
            return next;
        };
        next.functions = (before.functions.zip(next.functions)).map(|(all, more)| more.and(all));
        let Edited {
            functions,
            touched,
            changed_once,
        } = &mut next.edited;
        add(changed_once, before.edited.changed_once);
        add(functions, before.edited.functions);
        match (touched, before.edited.touched) {
            (Some(all), Some(more)) => add(all, more),
            (all, _) => *all = None,
        }
        next
    }

    /// The version kept last was not taken in: it changed this of the running one.
    pub(super) fn stays(&mut self, changed: Changed) {
        self.0 = Some(changed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(functions: Option<&[usize]>, edited: &[&str]) -> Changed {
        Changed {
            functions: functions.map(|f| velt_vir::Changed {
                functions: f.to_vec(),
                statics: f.iter().map(|i| i * 10).collect(),
                ..Default::default()
            }),
            edited: Edited {
                functions: edited.iter().map(|s| s.to_string()).collect(),
                touched: Some(edited.iter().map(|s| format!("of {s}")).collect()),
                changed_once: vec![],
            },
        }
    }

    #[test]
    fn a_save_after_an_overtaken_one_changes_what_both_did() {
        let mut ahead = Ahead::default();
        let first = ahead.with(changed(Some(&[4, 2]), &["f"]));
        assert_eq!(first, changed(Some(&[4, 2]), &["f"]));
        ahead.stays(first);
        assert!(!ahead.is_none());
        let both = ahead.with(changed(Some(&[3, 4]), &["g", "f"]));
        assert_eq!(both, changed(Some(&[2, 3, 4]), &["g", "f"]));
        assert!(ahead.is_none(), "taken in");
        ahead.stays(changed(None, &["h"]));
        let all = ahead.with(changed(Some(&[1]), &["f"]));
        assert_eq!(all, changed(None, &["f", "h"]), "a whole version between");
        let mut unknown = changed(None, &["g"]);
        unknown.edited.touched = None;
        ahead.stays(unknown);
        let all = ahead.with(changed(None, &["f"]));
        assert_eq!(all.edited.touched, None, "nor is it known of both");
    }
}
