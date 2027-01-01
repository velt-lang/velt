//! TRIAL: how wide a pass's waves are, and what their functions learn from one another.
use rustc_hash::{FxHashMap, FxHashSet};

use crate::vir::FuncId;

type Learned =
    std::collections::BTreeMap<&'static str, (usize, FxHashSet<FuncId>, FxHashMap<u64, f64>)>;

/// How wide the waves are: what was found before one began is built in it.
#[derive(Default)]
pub(in crate::lower) struct Waves {
    left: usize,
    pub(in crate::lower) now: Vec<f64>,
    all: Vec<Vec<f64>>,
    pub(in crate::lower) no: usize,
    /// Those being built, innermost last, each with when it began.
    open: Vec<(FuncId, std::time::Instant)>,
    told: FxHashMap<(&'static str, u64), (usize, FuncId, f64)>,
    learned: Learned,
    so_far: FxHashMap<String, FxHashSet<FuncId>>,
    slow: Vec<(f64, usize, String)>,
    /// Types, statics, layouts, functions: how many were made in functions, by how many of them, in which waves.
    pub(in crate::lower) made: [(usize, usize); 4],
    pub(in crate::lower) made_in: [FxHashSet<usize>; 4],
}

fn hash_of(k: &impl std::hash::Hash) -> u64 {
    std::hash::BuildHasher::hash_one(&rustc_hash::FxBuildHasher, k)
}

#[inline(always)]
pub(in crate::lower) fn wave_enter(f: FuncId) {
    if super::trial::quiet() {
        return;
    }
    WAVES.with_borrow_mut(|w| w.open.push((f, std::time::Instant::now())));
}

#[inline(always)]
pub(in crate::lower) fn wave_leave(name: impl FnOnce() -> String) {
    if super::trial::quiet() {
        return;
    }
    WAVES.with_borrow_mut(|w| {
        let Some((_, t)) = w.open.pop() else { return };
        let ms = t.elapsed().as_secs_f64() * 1e3;
        if ms > 4.0 {
            w.slow.push((ms, w.no, name()));
        }
    });
}

/// The wave, and how many functions are being built one inside the other.
pub(in crate::lower) fn wave_no() -> String {
    WAVES.with(|w| {
        w.try_borrow().map_or(String::new(), |w| {
            format!(
                "{} deep {} by {:?}",
                w.no,
                w.open.len(),
                w.open.last().map(|o| o.0)
            )
        })
    })
}

/// It chose the type that stands for `of`, or found it chosen.
#[inline(always)]
pub(in crate::lower) fn wave_chose(what: &'static str, of: &impl std::hash::Hash, had: bool) {
    if super::trial::quiet() {
        return;
    }
    if had {
        return wave_asked(what, of);
    }
    wave_told(what, of);
    WAVES.with_borrow_mut(|w| {
        if let Some((f, _)) = w.open.first().copied() {
            w.so_far
                .entry(format!("chose what stands for a {what}"))
                .or_default()
                .insert(f);
            super::trial::back(f);
        }
    });
}

/// The function being built told `of`.
#[inline(always)]
pub(in crate::lower) fn wave_told(what: &'static str, of: &impl std::hash::Hash) {
    if super::trial::quiet() {
        return;
    }
    WAVES.with_borrow_mut(|w| {
        let (Some((f, t)), outer) = (w.open.last().copied(), w.open.first().map(|o| o.0)) else {
            return;
        };
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let no = w.no;
        w.told
            .entry((what, hash_of(of)))
            .or_insert((no, outer.unwrap_or(f), ms));
    });
}

/// It reads `of`, which another one may have told.
#[inline(always)]
pub(in crate::lower) fn wave_asked(what: &'static str, of: &impl std::hash::Hash) {
    if super::trial::quiet() {
        return;
    }
    WAVES.with_borrow_mut(|w| {
        let Some((f, _)) = w.open.first().copied() else {
            return;
        };
        let k = hash_of(of);
        if let Some(&(no, by, ms)) = w.told.get(&(what, k)) {
            if no == w.no && by != f {
                let l = w.learned.entry(what).or_default();
                l.0 += 1;
                l.1.insert(f);
                l.2.insert(k, ms);
            }
        }
    });
}

#[inline(always)]
pub(in crate::lower) fn wave_so_far(at: &'static std::panic::Location<'static>) {
    if super::trial::quiet() {
        return;
    }
    WAVES.with(|w| {
        // (Asked for by what `say` prints as well.)
        let Ok(mut w) = w.try_borrow_mut() else {
            return;
        };
        if let Some((f, _)) = w.open.first().copied() {
            w.so_far.entry(at.to_string()).or_default().insert(f);
            super::trial::back(f);
        }
    });
}

thread_local! {
    pub(in crate::lower) static WAVES: std::cell::RefCell<Waves> = std::cell::RefCell::default();
}

impl Waves {
    pub(in crate::lower) fn next(&mut self, queued: usize) {
        if self.left == 0 {
            let w = std::mem::take(&mut self.now);
            if !w.is_empty() {
                self.all.push(w);
            }
            self.no += 1;
            self.left = queued;
        }
        self.left -= 1;
    }

    pub(in crate::lower) fn say(&mut self) {
        let w = std::mem::take(&mut self.now);
        self.all.push(w);
        self.left = 0;
        let all = std::mem::take(&mut self.all);
        let sum: f64 = all.iter().flatten().sum();
        let n: usize = all.iter().map(Vec::len).sum();
        let mut widths: Vec<usize> = all.iter().map(Vec::len).collect();
        let mut line = format!("WAVES {} of {n} functions, {sum:.0} ms", all.len());
        for k in [2usize, 4, 8] {
            // Each takes the next eight.
            let mut t = 0.0;
            for w in &all {
                let mut busy = vec![0.0f64; k];
                for some in w.chunks(8) {
                    let i = (0..k)
                        .min_by(|a, b| busy[*a].total_cmp(&busy[*b]))
                        .unwrap_or(0);
                    busy[i] += some.iter().sum::<f64>();
                }
                t += busy.iter().copied().fold(0.0, f64::max);
            }
            line += &format!(", {k} threads {t:.0} ms");
        }
        eprintln!("{line}; widths {:?}", &widths[..widths.len().min(60)]);
        let floor: f64 = all
            .iter()
            .map(|w| w.iter().copied().fold(0.0, f64::max))
            .sum();
        eprintln!("WAVES the slowest function of each, together: {floor:.0} ms");
        let each: Vec<String> = all
            .iter()
            .map(|w| {
                format!(
                    "{}:{:.0}/{:.1}",
                    w.len(),
                    w.iter().sum::<f64>(),
                    w.iter().copied().fold(0.0, f64::max)
                )
            })
            .collect();
        eprintln!("WAVES width:ms/slowest {}", each.join(" "));
        widths.sort_unstable();
        let few: usize = widths.iter().filter(|w| **w < 32).count();
        eprintln!("WAVES narrower than 32: {few}");
        for (i, what) in ["types", "statics", "layouts", "functions"]
            .into_iter()
            .enumerate()
        {
            eprintln!(
                "LEARNED made {what}: {} by {} functions, in {} waves",
                self.made[i].0,
                self.made[i].1,
                self.made_in[i].len()
            );
        }
        (self.made, self.made_in) = Default::default();
        for (what, (n, by, of)) in std::mem::take(&mut self.learned) {
            eprintln!("LEARNED in the same wave: {what}: {n} times by {} functions, of {} things; making these took {:.1} ms", by.len(), of.len(), of.values().sum::<f64>());
        }
        for (at, by) in std::mem::take(&mut self.so_far) {
            eprintln!("LEARNED so far: {at}: {} functions", by.len());
        }
        let mut slow = std::mem::take(&mut self.slow);
        slow.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (ms, no, name) in slow.iter().take(14) {
            eprintln!("LEARNED slow: {ms:.1} ms, wave {no}: {name}");
        }
        self.told.clear();
        self.no = 0;
    }
}

/// A function was built since `t`, when so many types, statics, layouts and functions were made.
pub(in crate::lower) fn built(t: std::time::Instant, was: [usize; 4], now: [usize; 4]) {
    WAVES.with_borrow_mut(|w| {
        w.now.push(t.elapsed().as_secs_f64() * 1e3);
        for i in 0..4 {
            let n = now[i] - was[i];
            w.made[i].0 += n;
            w.made[i].1 += usize::from(n > 0);
            if n > 0 {
                w.made_in[i].insert(w.no);
            }
        }
    });
}
