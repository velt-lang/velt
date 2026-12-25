//! A warm reload against the cold build of the same sources: what the two programs are compared by,
//! and `VELT_DEV_VERIFY=1`, which compares them on every reload (dev-warm-front-end.md "Testing").

use std::collections::{HashMap, HashSet};

use velt_vir::vir::Program;

use crate::driver::{self, BuildOptions, Session};

/// Whether `velt dev` also builds each warm version cold and compares the two:
/// `VELT_DEV_VERIFY=1`.
pub(super) fn verify_enabled() -> bool {
    std::env::var("VELT_DEV_VERIFY").is_ok_and(|v| v == "1" || v == "on")
}

/// The cold build a warm version is unlike, and where the two first differ.
pub(super) type Unlike = (Result<Program, driver::BuildError>, String);

/// The sources built cold into `cold`, which starts from the counted types the warm build started
/// from: `Ok` when that gives `program` and the diagnostics of `warm`, else the cold build and
/// where the two first differ.
pub(super) fn verify(
    opts: &BuildOptions,
    warm: &Session,
    program: &Program,
    cold: &mut Session,
) -> Result<(), Box<Unlike>> {
    let built = driver::compile_for_jit(cold, opts);
    let (said, says) = (warm.render_diagnostics(), cold.render_diagnostics());
    let why = match &built {
        Err(_) => "the cold build fails".to_string(),
        Ok(_) if said != says => format!("the warm one reports `{said}`, the cold one `{says}`"),
        Ok(built) => match difference(program, built) {
            Some(line) => line,
            None => return Ok(()),
        },
    };
    Err(Box::new((built, why)))
}

/// The first line in which the programs differ, if one does.
fn difference(warm: &Program, cold: &Program) -> Option<String> {
    let (warm, cold) = (comparable(warm.clone()), comparable(cold.clone()));
    if warm == cold {
        return None;
    }
    let first = (warm.lines().zip(cold.lines())).find(|(w, c)| w != c);
    Some(match first {
        Some((w, c)) => format!("`{}` for `{}`", w.trim(), c.trim()),
        None => "one has more functions".into(),
    })
}

/// `p` as text two builds are compared by. A kept program keeps the functions nothing reaches any
/// more (the ids are the kept lowering's), and numbers new static data after the kept data:
/// compared without them.
pub(super) fn comparable(mut p: Program) -> String {
    velt_opt::remove_unused_functions(&mut p);
    by_content(&p.to_string())
}

/// `vir` with every aggregate, extern and static named by what it is rather than by its index,
/// and their own lines left out: a kept lowering adds new ones after its own and keeps those an
/// edit no longer uses, where a cold lowering numbers what it meets in order. (An aggregate names
/// the aggregates of its fields; a cycle stays a bare `agg#…`.) Functions are named too, and
/// compared in name order.
pub(super) fn by_content(vir: &str) -> String {
    let kinds = ["agg#", "extern#", "static#"];
    let mut defs: HashMap<String, String> = HashMap::new();
    for line in vir.lines() {
        for kind in kinds {
            if let Some(rest) = line.strip_prefix(kind) {
                if let Some((n, def)) = rest.split_once(' ') {
                    defs.insert(format!("{kind}{n}"), def.to_string());
                }
            }
        }
    }
    fn names(text: &str, defs: &HashMap<String, String>, open: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        loop {
            let at = ["agg#", "extern#", "static#"]
                .iter()
                .filter_map(|k| rest.find(k).map(|i| (i, k.len())))
                .min();
            let Some((i, len)) = at else {
                out.push_str(rest);
                return out;
            };
            out.push_str(&rest[..i]);
            let digits = rest[i + len..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - i - len);
            let id = &rest[i..i + len + digits];
            match defs.get(id) {
                Some(def) if !open.iter().any(|o| o == id) => {
                    open.push(id.to_string());
                    let named = names(def, defs, open);
                    open.pop();
                    out.push_str(&format!("{}[{named}]", &id[..len - 1]));
                }
                _ => out.push_str(id),
            }
            rest = &rest[i + len + digits..];
        }
    }
    // Functions by name: `fn#N <linkage> <name>(…`.
    let mut fns: HashMap<String, String> = HashMap::new();
    for line in vir.lines() {
        if let Some(rest) = line.strip_prefix("fn#") {
            let mut words = rest.splitn(3, ' ');
            if let (Some(n), Some(_), Some(name)) = (words.next(), words.next(), words.next()) {
                let name = name.split('(').next().unwrap_or(name);
                fns.insert(format!("fn#{n}"), format!("fn[{name}]"));
            }
        }
    }
    let fn_names = |line: &str| -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(i) = rest.find("fn#") {
            out.push_str(&rest[..i]);
            let digits = rest[i + 3..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - i - 3);
            let id = &rest[i..i + 3 + digits];
            out.push_str(fns.get(id).map_or(id, String::as_str));
            rest = &rest[i + 3 + digits..];
        }
        out.push_str(rest);
        out
    };
    // The functions in name order (a kept program keeps its numbering, adding new ones last),
    // each a block from its header to the next top-level line.
    let mut blocks: Vec<String> = vec![];
    for line in vir.lines() {
        if kinds.iter().any(|k| line.starts_with(k)) {
            continue;
        }
        let line = fn_names(&names(line, &defs, &mut vec![]));
        let top = !line.starts_with(' ') && !line.starts_with('}');
        match blocks.last_mut() {
            Some(b) if !top => b.push_str(&line),
            _ => blocks.push(line),
        }
        if let Some(b) = blocks.last_mut() {
            b.push('\n');
        }
    }
    // An internal function no code calls or names never runs: a kept program keeps those the
    // edit stopped reaching (some stay named by its tables), a cold one never builds them.
    blocks.retain(|b| !b.trim().is_empty());
    let mut blocks: Vec<Option<String>> = blocks.into_iter().map(Some).collect();
    // The functions each block names (past its own header), and how many blocks name each one.
    let named: Vec<HashSet<String>> = (blocks.iter().flatten())
        .map(|b| match b.starts_with("fn[") {
            true => fns_named(b.split_once('\n').map_or("", |(_, body)| body)),
            false => fns_named(b),
        })
        .collect();
    let internal: Vec<Option<String>> = (blocks.iter().flatten())
        .map(|b| {
            let (name, rest) = b.strip_prefix("fn[")?.split_once(']')?;
            (rest.starts_with(" internal ")).then(|| name.to_string())
        })
        .collect();
    let mut at: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, name) in internal.iter().enumerate() {
        if let Some(name) = name {
            at.entry(name).or_default().push(i);
        }
    }
    // By other blocks than its own: a function only it calls is unused.
    let mut users = vec![0usize; blocks.len()];
    for (j, names) in named.iter().enumerate() {
        for &i in names.iter().filter_map(|n| at.get(n.as_str())).flatten() {
            users[i] += usize::from(i != j);
        }
    }
    let mut unused: Vec<usize> = (0..blocks.len())
        .filter(|&i| internal[i].is_some() && users[i] == 0)
        .collect();
    while let Some(j) = unused.pop() {
        blocks[j] = None;
        let names = named[j].iter().filter_map(|n| at.get(n.as_str()));
        for &i in names.flatten().filter(|&&i| i != j) {
            users[i] -= 1;
            if users[i] == 0 {
                unused.push(i);
            }
        }
    }
    let mut blocks: Vec<String> = blocks.into_iter().flatten().collect();
    blocks.sort();
    blocks.concat()
}

/// The names in the `fn[name]`s of `text`.
fn fns_named(text: &str) -> HashSet<String> {
    (text.split("fn[").skip(1))
        .filter_map(|t| Some(t.split_once(']')?.0.to_string()))
        .collect()
}
