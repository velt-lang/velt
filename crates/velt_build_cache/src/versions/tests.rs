use std::path::Path;

use super::format::{scope_dir, HEADER};
use super::merge::{merge, Limits, LIMITS};
use super::read::version_files;
use super::*;

const SCOPE: Key = Key([7; 32]);

fn cache(dir: &Path) -> Cache {
    Cache::new(dir, u64::MAX)
}

fn dir_of(cache: &Cache) -> std::path::PathBuf {
    scope_dir(&cache.own_dir(KIND), &SCOPE)
}

/// A version of `function` that saw `answer` to its second question.
fn version<'a>(function: &'a str, answer: &'a str, code: &'a [u8]) -> Version<'a> {
    let asked = |last: &'a str| -> Vec<(&[u8], &[u8])> {
        vec![(b"size of A", b"8"), (b"counted B", last.as_bytes())]
    };
    Version {
        function: function.as_bytes(),
        passes: vec![
            Pass {
                asked: asked("no"),
                told: vec![b"unmet B"],
            },
            Pass {
                asked: asked(answer),
                told: vec![b"shares A", b""],
            },
        ],
        calls: vec![b"g", b"h"],
        signature: b"(i64) -> i64",
        frame: function.starts_with("async").then_some(b"frame"),
        code,
    }
}

fn writer(versions: &[Version]) -> Writer {
    let mut w = Writer::new();
    versions.iter().for_each(|v| w.add(v));
    w
}

fn keep(cache: &Cache, versions: &[Version]) {
    assert!(cache.keep_versions(&SCOPE, &writer(versions)));
}

fn code_of(kept: &Kept, id: VersionId) -> Option<Vec<u8>> {
    kept.codes(&[id]).get(0).map(<[u8]>::to_vec)
}

/// Everything in `kept`, with its code, by function.
fn all(kept: &Kept) -> Vec<(Version<'_>, Vec<u8>)> {
    let ids: Vec<_> = kept.all().collect();
    let codes = kept.codes(&ids);
    let mut out: Vec<_> = (ids.iter().enumerate())
        .map(|(i, id)| (kept.version(*id).unwrap(), codes.get(i).unwrap().to_vec()))
        .collect();
    out.sort_by(|a, b| (a.0.function, &a.1).cmp(&(b.0.function, &b.1)));
    out
}

/// The code of the version of `function` that fits a program that answers with `answer` in its
/// last pass, and "8" and "no" before; and what was asked.
fn find(kept: &Kept, function: &str, answer: &str) -> (Option<Vec<u8>>, Vec<String>) {
    let mut asked = vec![];
    let mut ids: Vec<_> = kept.versions(function.as_bytes()).collect();
    for (pass, counted) in ["no", answer].into_iter().enumerate() {
        let mut answers = Answers::new(kept);
        ids.retain(|&id| {
            answers.fits(kept, id, pass, |q| {
                let q = String::from_utf8_lossy(q).into_owned();
                let a = if q == "size of A" { "8" } else { counted };
                asked.push(q);
                Some(a.as_bytes().to_vec())
            })
        });
    }
    let code = ids.first().and_then(|&id| code_of(kept, id));
    (code, asked)
}

#[test]
fn what_is_read_is_what_was_written() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let long = vec![9; 200_000];
    let mut versions = vec![
        version("async f", "no", b"code 1"),
        version("f", "yes", &long),
        version("g", "no", b""),
        version("h", "no", b"code 4"),
    ];
    versions[3].passes.clear();
    versions[3].calls.clear();
    keep(&cache, &versions);
    let kept = cache.versions(&[SCOPE]);
    assert_eq!(kept.len(), 4);
    let read = all(&kept);
    for (want, (mut got, code)) in versions.into_iter().zip(read) {
        got.code = &code;
        assert_eq!(got, want);
    }
    let f = kept.versions(b"f").next().unwrap();
    assert_eq!(kept.passes(f), Some(2));
    assert_eq!(kept.told(f, 0), Some(vec![&b"unmet B"[..]]));
    assert_eq!(kept.told(f, 2), None);
    assert_eq!(kept.versions(b"e").count(), 0);
    assert_eq!(kept.versions(b"z").count(), 0);
}

/// The version whose answers are the program's is found among several, in several files, and each
/// question is asked once in a pass, whichever file it is in.
#[test]
fn the_version_with_the_programs_answers_is_found() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[version("f", "no", b"uncounted")]);
    keep(&cache, &[version("f", "yes", b"counted")]);
    let kept = cache.versions(&[SCOPE]);
    assert_eq!(kept.versions(b"f").count(), 2);
    let (code, asked) = find(&kept, "f", "yes");
    assert_eq!(code.as_deref(), Some(&b"counted"[..]));
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert_eq!(find(&kept, "f", "no").0.unwrap(), b"uncounted");
    assert_eq!(find(&kept, "f", "perhaps").0, None);
}

/// After the first answer that differs, nothing more is asked; a question without an answer fits
/// nothing.
#[test]
fn nothing_is_asked_after_a_difference() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[version("f", "no", b"code")]);
    let kept = cache.versions(&[SCOPE]);
    let id = kept.versions(b"f").next().unwrap();
    for answer in [Some(b"16".to_vec()), None] {
        let mut asked = vec![];
        let fits = Answers::new(&kept).fits(&kept, id, 0, |q| {
            asked.push(q.to_vec());
            answer.clone()
        });
        assert!(!fits);
        assert_eq!(asked, [b"size of A"]);
    }
    assert!(!Answers::new(&kept).fits(&kept, id, 2, |_| panic!("asked of a pass there isn't")));
}

/// Every cut and every changed byte of a file: no version that differs from what was written, and
/// no panic. A file whose head is damaged is removed; one whose code is keeps the other versions.
#[test]
fn a_damaged_file_gives_nothing_wrong() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let versions = [version("f", "no", b"code f"), version("g", "no", b"code g")];
    keep(&cache, &versions);
    let path = version_files(&dir_of(&cache)).remove(0);
    let good = std::fs::read(&path).unwrap();
    let code = good.len() - b"code fcode g".len();
    let check = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let kept = cache.versions(&[SCOPE]);
        let ids: Vec<_> = kept.all().collect();
        let found = kept.codes(&ids);
        for (i, id) in ids.iter().enumerate() {
            let mut v = kept.version(*id).unwrap();
            if let Some(code) = found.get(i) {
                v.code = code;
                assert!(versions.contains(&v));
            }
        }
        (
            ids.len(),
            (0..ids.len()).filter(|&i| found.get(i).is_some()).count(),
            path.exists(),
        )
    };
    for len in 0..good.len() {
        assert_eq!(check(&good[..len]), (0, 0, false), "cut at {len}");
    }
    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 0x41;
        let want = if at < code {
            (0, 0, false)
        } else {
            (2, 1, true)
        };
        assert_eq!(check(&bad), want, "byte {at}");
    }
    let mut longer = good.clone();
    longer.push(0);
    assert_eq!(check(&longer), (0, 0, false));
    assert_eq!(check(&good), (2, 2, true));
}

/// Numbers that point nowhere, under a checksum that is right: nothing is found, no panic.
#[test]
fn numbers_out_of_range_fit_nothing() {
    use super::format::Header;
    let (bytes, code) = {
        let w = writer(&[version("f", "no", b"code f"), version("g", "no", b"code g")]);
        (w.encode(&SCOPE).unwrap(), w.code().to_vec())
    };
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let dir = dir_of(&cache);
    std::fs::create_dir_all(&dir).unwrap();
    for at in (HEADER..bytes.len() - 3).step_by(1) {
        for number in [u32::MAX, 1 << 31, 1000] {
            let mut head = bytes[HEADER..].to_vec();
            head[at - HEADER..at - HEADER + 4].copy_from_slice(&number.to_le_bytes());
            let mut file = Header::decode(&bytes).unwrap().encode(&head);
            file.extend_from_slice(&head);
            file.extend_from_slice(&code);
            std::fs::write(dir.join("x.fnv"), file).unwrap();
            let kept = cache.versions(&[SCOPE]);
            assert_eq!(kept.len(), 2);
            let ids: Vec<_> = kept.all().collect();
            kept.codes(&ids);
            for id in ids {
                kept.version(id);
                kept.told(id, 1);
                for pass in 0..3 {
                    Answers::new(&kept).fits(&kept, id, pass, |_| Some(b"8".to_vec()));
                }
            }
            for name in ["f", "g", "h"] {
                find(&kept, name, "no");
            }
        }
    }
}

/// Another scope's file, in this one's directory: not taken.
#[test]
fn a_file_of_another_scope_is_as_none() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[version("f", "no", b"code")]);
    let other = Key([8; 32]);
    assert!(cache.versions(&[other]).is_empty());
    let from = version_files(&dir_of(&cache)).remove(0);
    let dir = scope_dir(&cache.own_dir(KIND), &other);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&from, dir.join(from.file_name().unwrap())).unwrap();
    assert!(cache.versions(&[other]).is_empty());
    assert_eq!(cache.versions(&[other, SCOPE]).len(), 1);
}

/// Builds that write and merge at the same time lose nothing.
#[test]
fn writers_at_the_same_time_lose_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (threads, each) = (8, 12);
    std::thread::scope(|s| {
        for t in 0..threads {
            let root = tmp.path();
            s.spawn(move || {
                let cache = cache(root);
                for n in 0..each {
                    let (own, shared) = (format!("f{t}-{n}"), format!("shared{n}"));
                    keep(
                        &cache,
                        &[
                            version(&own, "no", own.as_bytes()),
                            version(&shared, "no", shared.as_bytes()),
                        ],
                    );
                    for (v, code) in all(&cache.versions(&[SCOPE])) {
                        assert_eq!(v.function, code);
                    }
                }
            });
        }
    });
    let cache = cache(tmp.path());
    let kept = cache.versions(&[SCOPE]);
    let mut names: Vec<_> = kept
        .all()
        .map(|v| kept.version(v).unwrap().function)
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), threads * each + each);
}

/// Threads that read code of one `Kept` at the same time each get theirs.
#[test]
fn threads_read_code_of_one_file() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let names: Vec<String> = (0..8).map(|n| format!("f{n}")).collect();
    let codes: Vec<Vec<u8>> = (0..8).map(|n| vec![n; 200_000]).collect();
    let versions: Vec<_> = (names.iter().zip(&codes))
        .map(|(name, code)| version(name, "no", code))
        .collect();
    keep(&cache, &versions);
    let kept = cache.versions(&[SCOPE]);
    std::thread::scope(|s| {
        for (name, code) in names.iter().zip(&codes) {
            let kept = &kept;
            s.spawn(move || {
                let id = kept.versions(name.as_bytes()).next().unwrap();
                for n in 0..400 {
                    assert!(code_of(kept, id).as_ref() == Some(code), "read {n}");
                }
            });
        }
    });
}

/// A question that has no answer for one version is asked again for the next.
#[test]
fn a_question_without_an_answer_is_asked_again() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(
        &cache,
        &[version("f", "no", b"f"), version("g", "no", b"g")],
    );
    let kept = cache.versions(&[SCOPE]);
    let id = |name: &'static str| kept.versions(name.as_bytes()).next().unwrap();
    let mut answers = Answers::new(&kept);
    assert!(!answers.fits(&kept, id("f"), 0, |_| None));
    let ask = |q: &[u8]| Some(if q == b"size of A" { "8" } else { "no" }.into());
    assert!(answers.fits(&kept, id("g"), 0, ask));
}

/// A merge leaves out a version whose code is damaged, unless another file has it whole.
#[test]
fn a_merge_leaves_out_damaged_code() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[version("f", "no", b"code f")]);
    let path = version_files(&dir_of(&cache)).remove(0);
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&path, bytes).unwrap();
    keep(&cache, &[version("g", "no", b"code g")]);
    assert!(merge(&dir_of(&cache), &SCOPE, LIMITS));
    let kept = cache.versions(&[SCOPE]);
    assert_eq!(kept.len(), 1);
    assert_eq!(find(&kept, "g", "no").0.unwrap(), b"code g");
    drop(kept);
    // Damage it again, last used and so looked at first.
    let mut w = Writer::new();
    w.add_used(&version("f", "no", b"code f"), u32::MAX);
    assert!(cache.keep_versions(&SCOPE, &w));
    let damaged = (version_files(&dir_of(&cache)).into_iter())
        .find(|p| std::fs::read(p).unwrap().ends_with(b"code f"));
    let mut bytes = std::fs::read(damaged.as_ref().unwrap()).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(damaged.unwrap(), bytes).unwrap();
    keep(&cache, &[version("f", "no", b"code f")]);
    assert!(merge(&dir_of(&cache), &SCOPE, LIMITS));
    let kept = cache.versions(&[SCOPE]);
    assert_eq!(kept.len(), 2);
    assert_eq!(find(&kept, "f", "no").0.unwrap(), b"code f");
}

/// The same versions from two builds are one file.
#[test]
fn the_same_versions_twice_are_one_file() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let make = || {
        let mut w = Writer::new();
        w.add_used(&version("f", "no", b"code"), 5);
        w.add_used(&version("f", "no", b"code"), 5);
        w
    };
    cache.keep_versions(&SCOPE, &make());
    cache.keep_versions(&SCOPE, &make());
    assert_eq!(version_files(&dir_of(&cache)).len(), 1);
    assert_eq!(cache.versions(&[SCOPE]).len(), 1);
}

/// More than [`FILES`] files become one, with every version once.
#[test]
fn many_files_become_one() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let names: Vec<String> = (0..=FILES).map(|n| format!("f{n}")).collect();
    for (i, name) in names.iter().enumerate() {
        assert_eq!(version_files(&dir_of(&cache)).len(), i);
        keep(
            &cache,
            &[
                version(name, "no", name.as_bytes()),
                version("g", "no", b"g"),
            ],
        );
    }
    assert_eq!(version_files(&dir_of(&cache)).len(), 1);
    let kept = cache.versions(&[SCOPE]);
    assert_eq!(kept.len(), names.len() + 1);
    for name in &names {
        assert_eq!(find(&kept, name, "no").0.unwrap(), name.as_bytes());
    }
}

/// A build that opened the files before a merge reads what they had, and one that is merging keeps
/// others from it.
#[test]
fn a_merge_takes_nothing_from_a_reader() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[version("f", "no", b"code f")]);
    keep(&cache, &[version("g", "no", b"code g")]);
    let before = cache.versions(&[SCOPE]);
    let dir = dir_of(&cache);
    let lock = std::fs::File::create(dir.join("lock")).unwrap();
    lock.lock().unwrap();
    assert!(!merge(&dir, &SCOPE, LIMITS));
    drop(lock);
    assert!(merge(&dir, &SCOPE, LIMITS));
    assert_eq!(find(&before, "f", "no").0.unwrap(), b"code f");
    assert_eq!(find(&before, "g", "no").0.unwrap(), b"code g");
    drop(before);
    // Windows leaves a file that was open: its versions are there twice until the next merge.
    merge(&dir, &SCOPE, LIMITS);
    assert_eq!(version_files(&dir).len(), 1);
    assert_eq!(cache.versions(&[SCOPE]).len(), 2);
}

/// A file cut short after it was opened: its code is as none.
#[test]
fn a_file_cut_short_while_open_gives_no_code() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[version("f", "no", b"code f")]);
    let kept = cache.versions(&[SCOPE]);
    let path = version_files(&dir_of(&cache)).remove(0);
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(std::fs::metadata(&path).unwrap().len() - 1)
        .unwrap();
    assert_eq!(find(&kept, "f", "no").0, None);
}

/// A merge leaves out the versions that were not used for longest.
#[test]
fn a_merge_keeps_what_was_used_last() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let mut w = Writer::new();
    for (answer, used) in [("a", 1), ("b", 2), ("c", 3)] {
        w.add_used(&version("f", answer, answer.as_bytes()), used);
    }
    cache.keep_versions(&SCOPE, &w);
    // "a" is used now, which a file of its own says.
    let kept = cache.versions(&[SCOPE]);
    let a = kept
        .all()
        .find(|v| code_of(&kept, *v).as_deref() == Some(b"a"));
    cache.note_uses(&kept, &[a.unwrap()], 0);
    drop(kept);
    let files = version_files(&dir_of(&cache)).len();
    assert_eq!(files, 2);
    // Noted already: nothing more is written.
    let kept = cache.versions(&[SCOPE]);
    let ids: Vec<_> = kept.all().collect();
    cache.note_uses(
        &kept,
        &[a.unwrap(), ids[0]].map(|_| {
            *ids.iter()
                .find(|v| code_of(&kept, **v).as_deref() == Some(b"a"))
                .unwrap()
        }),
        0,
    );
    drop(kept);
    assert_eq!(version_files(&dir_of(&cache)).len(), files);
    let left = |limits| {
        assert!(merge(&dir_of(&cache), &SCOPE, limits));
        let kept = cache.versions(&[SCOPE]);
        all(&kept)
            .into_iter()
            .map(|(_, code)| code)
            .collect::<Vec<_>>()
    };
    let two = Limits {
        per_function: 2,
        ..LIMITS
    };
    assert_eq!(left(two), [b"a", b"c"]);
    assert_eq!(left(Limits { code: 1, ..LIMITS }), [b"a"]);
}

/// A version that several files have counts once towards a function's.
#[test]
fn a_version_in_two_files_counts_once() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let mut w = Writer::new();
    w.add_used(&version("f", "a", b"a"), 3);
    cache.keep_versions(&SCOPE, &w);
    w.add_used(&version("f", "b", b"b"), 2);
    cache.keep_versions(&SCOPE, &w);
    let two = Limits {
        per_function: 2,
        ..LIMITS
    };
    assert!(merge(&dir_of(&cache), &SCOPE, two));
    assert_eq!(cache.versions(&[SCOPE]).len(), 2);
}

/// The same answers in other passes are another version.
#[test]
fn passes_are_part_of_what_a_version_is() {
    let one = version("f", "no", b"code");
    let mut other = one.clone();
    let moved = other.passes[1].asked.remove(0);
    other.passes[0].asked.push(moved);
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    keep(&cache, &[one, other]);
    assert_eq!(cache.versions(&[SCOPE]).len(), 2);
}

/// A cache that can't be written costs only the speed.
#[test]
fn a_cache_that_cannot_be_written_keeps_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("file");
    std::fs::write(&file, "").unwrap();
    let cache = cache(&file);
    assert!(!cache.keep_versions(&SCOPE, &writer(&[version("f", "no", b"code")])));
    assert!(cache.versions(&[SCOPE]).is_empty());
}

/// Each build is told how many came before it; what can't be read counts from 0 again.
#[test]
fn builds_are_counted_by_scope() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = cache(tmp.path());
    let counts: Vec<u64> = (0..3).map(|_| cache.count_build(&SCOPE)).collect();
    assert_eq!(counts, [0, 1, 2]);
    assert_eq!(cache.count_build(&Key([9; 32])), 0);
    std::fs::write(dir_of(&cache).join("builds"), "x").unwrap();
    assert_eq!(
        [cache.count_build(&SCOPE), cache.count_build(&SCOPE)],
        [0, 1]
    );
}
