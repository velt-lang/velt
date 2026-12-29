//! What a swappable function can assume about its arguments. A caller in an older stack
//! frame still calls through the same trampoline, even several saves later (#7979).

use super::fact::Fact;
use super::params::ParamFacts;
use std::sync::Arc;
use velt_common::chunks::{self, Chunks};

/// The assumptions of the running code, by symbol. None only at a fresh start. Cheap to
/// lend to several attempts at a save: only a version that goes live replaces this.
#[derive(Clone, Default)]
pub struct DevParams(Option<Arc<ParamFacts>>);

impl DevParams {
    /// Include the values from every earlier version, even if this one has just one
    /// constant caller. Without an earlier guarantee, don't start assuming one:
    /// even a name absent in the last version may have had a caller before that.
    pub(crate) fn include_running(&self, mut next: ParamFacts) -> ParamFacts {
        if let Some(before) = &self.0 {
            next.retain(|name, args| {
                let Some(old) = before.get(name).filter(|old| old.len() == args.len()) else {
                    return false;
                };
                for (f, was) in args.iter_mut().zip(old) {
                    *f = f.zip(*was).map(|(a, b)| a.join(b));
                }
                args.iter().any(Option::is_some)
            });
        }
        next
    }

    pub(crate) fn used(params: Arc<ParamFacts>) -> Self {
        Self(Some(params))
    }

    /// The new code accepts values an earlier version need not have accepted. Switch
    /// those callees before exposing a new caller to a running thread.
    pub fn widened<'a>(&'a self, next: &'a Self) -> impl Iterator<Item = &'a str> {
        // Most body edits keep the same map. Don't walk it on every save.
        let changed = self
            .0
            .as_ref()
            .filter(|old| !next.0.as_ref().is_some_and(|new| Arc::ptr_eq(old, new)));
        changed
            .into_iter()
            .flat_map(|m| m.iter())
            .filter_map(move |(name, old)| {
                (next.0.as_ref().and_then(|m| m.get(name)) != Some(old)).then_some(name.as_str())
            })
    }

    /// A restart can start directly from optimized code. Its check must reproduce
    /// these assumptions, which can be weaker than the source alone would give.
    pub fn written(&self) -> Vec<u8> {
        let mut out = vec![];
        let Some(map) = self.0.as_ref() else {
            return out;
        };
        let mut entries: Vec<_> = map.iter().collect();
        entries.sort_unstable_by_key(|(name, _)| *name);
        chunks::list(&mut out, entries.into_iter(), |out, (key, params)| {
            chunks::put(out, key.as_bytes());
            chunks::list(out, params.iter(), |out, arg| {
                let Some(f) = arg else {
                    chunks::number(out, 0);
                    return;
                };
                let flags = 1
                    | (u64::from(f.integral) << 1)
                    | (u64::from(f.nan) << 2)
                    | (u64::from(f.neg_zero) << 3);
                chunks::number(out, flags);
                chunks::number(out, f.lo.to_bits());
                chunks::number(out, f.hi.to_bits());
            });
        });
        out
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return Some(Self::default());
        }
        let mut c = Chunks(bytes);
        let entries = c.list(|c| {
            let name = c.text()?;
            let args = c.list(|c| {
                let flags = c.number()?;
                if flags == 0 {
                    return Some(None);
                }
                if flags > 15 || flags & 1 == 0 {
                    return None;
                }
                Some(Some(Fact {
                    lo: f64::from_bits(c.number()?),
                    hi: f64::from_bits(c.number()?),
                    integral: flags & 2 != 0,
                    nan: flags & 4 != 0,
                    neg_zero: flags & 8 != 0,
                }))
            })?;
            Some((name, args))
        })?;
        c.0.is_empty()
            .then(|| Self::used(Arc::new(entries.into_iter().collect())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn facts(n: i128) -> ParamFacts {
        [("score".into(), vec![Some(Fact::int(n, n)), None])]
            .into_iter()
            .collect()
    }
    #[test]
    fn old_arguments_stay_possible_through_saves_and_a_restart() {
        let first = DevParams::used(Arc::new(facts(-1)));
        assert!(first.widened(&first.clone()).next().is_none());
        let both = DevParams::used(Arc::new(first.include_running(facts(4))));
        assert_eq!(first.widened(&both).collect::<Vec<_>>(), ["score"]);
        let bytes = both.written();
        assert!(DevParams::read(&bytes[..bytes.len() - 1]).is_none());
        let next = DevParams::read(&bytes).unwrap();
        let reverted = next.include_running(facts(-1));
        assert_eq!(reverted["score"][0], Some(Fact::int(-1, 4)));
        let lost = DevParams::used(Arc::new(ParamFacts::default()));
        assert_eq!(next.widened(&lost).collect::<Vec<_>>(), ["score"]);
        assert!(lost.include_running(facts(4)).is_empty());
        assert!(lost.widened(&next).next().is_none());
    }
}
