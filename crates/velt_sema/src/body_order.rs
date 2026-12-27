//! Test schedules for the body-order comparison. A seed is local to one check. The
//! loader and generator can run other checks while this one is suspended.
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
pub enum Order {
    #[default]
    Forward,
    Reverse,
    Random(u64),
}

impl Order {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "forward" => Some(Self::Forward),
            "reverse" => Some(Self::Reverse),
            _ => s.strip_prefix("random:")?.parse().ok().map(Self::Random),
        }
    }

    pub(crate) fn apply<T>(self, items: &mut [T]) {
        match self {
            Self::Forward => {}
            Self::Reverse => items.reverse(),
            Self::Random(mut seed) => {
                // Fisher-Yates with SplitMix64, including seed zero. A draw per position,
                // independent of hash table order and the host's pointer width.
                for i in (1..items.len()).rev() {
                    seed = seed.wrapping_add(0x9e3779b97f4a7c15);
                    let mut z = seed;
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
                    items.swap(i, ((z ^ (z >> 31)) % (i as u64 + 1)) as usize);
                }
            }
        }
    }
}

thread_local! {
    static ORDER: Cell<Order> = Cell::new(std::env::var("VELT_CHECK_BODIES")
        .ok().as_deref().and_then(Order::parse).unwrap_or_default());
}

pub(crate) fn current() -> Order {
    ORDER.get()
}

/// One report per schedule. No colon in a file name on Windows.
pub fn report_path(kind: &str) -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("VELT_BODY_REPORT")?;
    let name = match current() {
        Order::Forward => "forward".to_string(),
        Order::Reverse => "reverse".to_string(),
        Order::Random(seed) => format!("random-{seed}"),
    };
    Some(std::path::PathBuf::from(dir).join(format!("{name}.{kind}")))
}

/// Run a check under this schedule without changing the environment of other threads.
pub fn with<T>(order: Order, check: impl FnOnce() -> T) -> T {
    struct Reset(Order);
    impl Drop for Reset {
        fn drop(&mut self) {
            ORDER.set(self.0);
        }
    }
    let _reset = Reset(ORDER.replace(order));
    check()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_checks_repeat_and_leave_the_other_checks_alone() {
        let run = |order: &str| {
            let mut ids = [0, 1, 2, 3, 4, 5, 6, 7];
            with(Order::parse(order).unwrap(), || current().apply(&mut ids));
            ids
        };
        assert_eq!(run("reverse"), [7, 6, 5, 4, 3, 2, 1, 0]);
        assert_ne!(run("random:0"), run("random:1"));
        assert_eq!(run("random:0"), run("random:0"));
        let mut ids = run("random:0");
        ids.sort();
        assert_eq!(ids, run("forward"));
    }
}
