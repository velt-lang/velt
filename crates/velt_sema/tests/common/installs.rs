//! Programs that install a handler on the workers, checked for the errors that say each worker has a
//! copy of its own.

use super::programs::load_src;

/// Fails with each of `programs` that is refused, or, with `refused`, accepted.
pub fn check(refused: bool, programs: impl Iterator<Item = (&'static str, String)>) {
    let programs: Vec<_> = programs.collect();
    let wrong = |(body, src): &(&str, String)| {
        let mut l = load_src(src);
        // The class the loader gives the program's own modules.
        let own = l.modules.iter_mut().filter(|m| !m.is_std);
        own.for_each(|m| m.worker_class = velt_sema::WorkerClass::App);
        let (_, d) = l.check();
        let right = match refused {
            true => d
                .iter()
                .any(|d| d.is_error() && l.render(&vec![d.clone()]).contains("each worker")),
            false => !d.iter().any(|d| d.is_error()),
        };
        (!right).then(|| format!("WRONG {body}\n{}\n", l.render(&d)))
    };
    // A few at a time: each checks a program of its own.
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts = programs.chunks(programs.len().div_ceil(4));
        let runs: Vec<_> = parts
            .map(|p| s.spawn(move || p.iter().filter_map(wrong).collect::<Vec<_>>()))
            .collect();
        (runs.into_iter()).flat_map(|r| r.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "\n{}", wrong.concat());
}
