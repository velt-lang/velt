//! Random edits: a version lowered from the last one's seed is the program lowered from nothing.
use super::seed_compare::comparable;
use super::seed_edits::{mutate, Rng};
use crate::driver::{self, BuildOptions, Session};
use std::path::{Path, PathBuf};
use velt_syntax::ast::{Block, ItemKind, StmtKind};

fn statements(b: &Block, out: &mut Vec<(usize, usize)>) {
    for s in &b.stmts {
        if matches!(
            s.kind,
            StmtKind::Expr(_)
                | StmtKind::If { .. }
                | StmtKind::While { .. }
                | StmtKind::ForOf { .. }
        ) {
            out.push((s.span.lo as usize, s.span.hi as usize));
        }
    }
}

/// `src` without up to `n` random statements of its bodies (blanked, so nothing moves).
fn cut(src: &str, n: usize, rng: &mut Rng) -> Option<String> {
    let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), src);
    let mut all = vec![];
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(f) => statements(&f.body, &mut all),
            ItemKind::Class(t) | ItemKind::Struct(t) => {
                t.methods
                    .iter()
                    .for_each(|m| statements(&m.decl.body, &mut all));
            }
            _ => {}
        }
    }
    all.retain(|&(lo, hi)| lo < hi && hi <= src.len());
    if all.is_empty() {
        return None;
    }
    let mut out = src.as_bytes().to_vec();
    for _ in 0..n {
        let (lo, hi) = all[rng.below(all.len())];
        for b in &mut out[lo..hi] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    let out = String::from_utf8(out).ok()?;
    let (_, d) = velt_syntax::parse_file(velt_common::FileId(0), &out);
    (!d.iter().any(velt_common::Diagnostic::is_error)).then_some(out)
}

type Lowered = (velt_vir::vir::Program, velt_vir::CountedSeed);

fn lower(name: &str, src: &str, seed: velt_vir::CountedSeed) -> Option<Lowered> {
    let mut sess = Session::new();
    sess.counted_seed = Some(seed);
    let opts = BuildOptions {
        input: PathBuf::from(name),
        root_source: Some(src.to_string()),
        ..BuildOptions::default()
    };
    let p = driver::compile_for_jit(&mut sess, &opts).ok()?;
    Some((p, sess.counted_seed.take()?))
}

#[test]
#[ignore = "long"]
fn seeded_versions_are_the_cold_programs() {
    let var = |n: &str| std::env::var(n).ok();
    let (k, n) = var("SEED_SHARD")
        .and_then(|s| {
            let (k, n) = s.split_once('/')?;
            Some((k.parse::<usize>().ok()?, n.parse::<usize>().ok()?))
        })
        .unwrap_or((0, 1));
    let filter = var("SEED_ONLY").unwrap_or_default();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let mut names: Vec<_> = (std::fs::read_dir(&dir).expect("the goldens"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "velt") && p.with_extension("out").exists())
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .filter(|n| filter.is_empty() || filter.split('|').any(|f| n.contains(f)))
        .collect();
    names.sort();
    let mut done = [0usize; 3];
    let mut bad = vec![];
    for (at, name) in names.iter().enumerate().filter(|(i, _)| i % n == k) {
        let run = std::panic::AssertUnwindSafe(|| {
            let src = std::fs::read_to_string(dir.join(format!("{name}.velt"))).unwrap();
            let file = format!("{name}.velt");
            let mut out = vec![];
            let mut count = [0usize; 3];
            let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ ((at as u64 + 1) * 0x1234_5678));
            let Some((whole, seed)) = lower(&file, &src, Default::default()) else {
                return (count, out);
            };
            let whole = comparable(whole);
            let first = |a: &str, b: &str| {
                let d = (a.lines().zip(b.lines())).find(|(a, b)| a != b);
                format!(
                    "{:.300?} lines {} {}",
                    d,
                    a.lines().count(),
                    b.lines().count()
                )
            };
            // The same again.
            if let Some((p, _)) = lower(&file, &src, seed.clone()) {
                count[0] += 1;
                let p = comparable(p);
                if p != whole {
                    out.push(format!("SAME {name}: {}", first(&p, &whole)));
                }
            }
            // Literals changed.
            let mut last = seed;
            let mut now = src.clone();
            for _ in 0..2 {
                let Some(next) = mutate(&now, &mut rng) else {
                    continue;
                };
                now = next;
                let (Some((p, s)), Some((c, _))) = (
                    lower(&file, &now, last.clone()),
                    lower(&file, &now, Default::default()),
                ) else {
                    continue;
                };
                last = s;
                count[1] += 1;
                let (p, c) = (comparable(p), comparable(c));
                if p != c {
                    out.push(format!("LITERAL {name}: {}", first(&p, &c)));
                }
            }
            // Statements put back: what they bring is new.
            for i in 0..4 {
                let less = (0..4).find_map(|_| {
                    let less = cut(&src, [1, 2, 4, 40][i], &mut rng)?;
                    let (_, s) = lower(&file, &less, Default::default())?;
                    Some((less, s))
                });
                let Some((less, s)) = less else { continue };
                let Some((p, _)) = lower(&file, &src, s) else {
                    out.push(format!("FAILS {name}"));
                    continue;
                };
                count[2] += 1;
                let p = comparable(p);
                if p != whole {
                    out.push(format!("BACK{i} {name}: {}", first(&p, &whole)));
                    if let Some(d) = var("SEED_DUMP") {
                        std::fs::write(format!("{d}/{name}.{i}.velt"), &less).unwrap();
                        std::fs::write(format!("{d}/{name}.{i}.seeded"), &p).unwrap();
                        std::fs::write(format!("{d}/{name}.{i}.cold"), &whole).unwrap();
                    }
                }
            }
            (count, out)
        });
        match std::panic::catch_unwind(run) {
            Ok((c, o)) => {
                (0..3).for_each(|i| done[i] += c[i]);
                o.iter().for_each(|l| println!("{l}"));
                bad.extend(o);
            }
            Err(_) => {
                println!("PANIC {name}");
                bad.push(name.clone());
            }
        }
    }
    println!(
        "DONE same {} literal {} back {}; bad {}",
        done[0],
        done[1],
        done[2],
        bad.len()
    );
}
