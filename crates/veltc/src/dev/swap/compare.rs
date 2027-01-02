//! A warm reload against the cold build of the same sources: what the two programs are compared by,
//! and `VELT_DEV_VERIFY=1`, which compares them on every reload (dev-warm-front-end.md "Testing").

use std::collections::{hash_map::DefaultHasher, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use velt_vir::vir::{Const, Function, Program, StaticData};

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
/// where the two first differ. `library`: the warm one has std's modules in the hook library.
pub(super) fn verify(
    opts: &BuildOptions,
    warm: &Session,
    program: &Program,
    cold: &mut Session,
    library: bool,
) -> Result<(), Box<Unlike>> {
    let built = driver::compared_with_library(library, || driver::compile_for_jit(cold, opts));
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
    let (warm, cold) = comparable(warm.whole().into_owned(), cold.whole().into_owned());
    if warm == cold {
        return None;
    }
    let first = (warm.lines().zip(cold.lines())).find(|(w, c)| w != c);
    Some(match first {
        Some((w, c)) => format!("`{}` for `{}`", w.trim(), c.trim()),
        None => "one has more functions".into(),
    })
}

/// Two builds, warm and cold, as text they are compared by. A kept program keeps the functions nothing reaches any
/// more (the ids are the kept lowering's), and numbers new static data after the kept data: compared without them.
/// The cycle collector's list has the glue of theirs in it too, as a value made before may need it: those entries go
/// out of the warm one's, and the rest, with the functions only they name, is compared.
/// So do the closures it keeps count as values module state may hold, which one made before may be: the warm one may say
/// less of a parameter (`noalias`, `frozen`) than the cold one, never more.
pub(super) fn comparable(mut warm: Program, mut cold: Program) -> (String, String) {
    say_no_more(&mut cold, &warm);
    let made: HashSet<String> = glue_list(&cold).into_iter().map(|e| e.glue).collect();
    let text = |p: &mut Program| {
        let mut list = glue_list(p);
        list.retain(|e| made.contains(&e.glue));
        let said: String = (list.iter())
            .map(|e| format!("\ncollected {}: {}", e.glue, e.of))
            .collect();
        put_glue_list(p, &list);
        velt_opt::remove_unused_functions(p);
        by_content(&p.to_string()) + &said
    };
    (text(&mut warm), text(&mut cold))
}

/// Takes from `p` what it says of a parameter alone being reached by it that `than` doesn't say.
fn say_no_more(p: &mut Program, than: &Program) {
    let said: HashMap<&str, &Function> = (than.funcs.iter())
        .map(|f| (f.symbol.as_str(), f))
        .collect();
    for f in &mut p.funcs {
        let Some(other) = said.get(f.symbol.as_str()) else {
            continue;
        };
        for (attrs, other) in f.param_attrs.iter_mut().zip(&other.param_attrs) {
            attrs.noalias &= other.noalias;
            attrs.frozen &= other.frozen;
        }
    }
}

/// An entry of the cycle collector's list: a type's glue and what the list says of it.
struct Collected {
    glue: String,
    of: String,
    /// Its two words, and what they point at.
    words: [([u8; 8], Option<Const>); 2],
}

/// The entries of the cycle collector's list in `p`, by the names of their glue.
fn glue_list(p: &Program) -> Vec<Collected> {
    let pointed = |s: &StaticData, at: usize| {
        let found = s.relocs.iter().find(|(o, _)| *o as usize == at);
        found.map(|(_, c)| c.clone())
    };
    let word = |s: &StaticData, at: usize| -> [u8; 8] {
        let mut w = [0; 8];
        w.copy_from_slice(&s.bytes[at..at + 8]);
        w
    };
    let name = |w: &([u8; 8], Option<Const>)| match &w.1 {
        Some(Const::Func(f)) => p.funcs[f.0 as usize].symbol.clone(),
        // A type's descriptor: its words, and the glue it names.
        Some(Const::Static(d)) => {
            let of = &p.statics[d.0 as usize];
            let glue = of.relocs.iter().map(|(at, c)| match c {
                Const::Func(f) => format!("{at} {}", p.funcs[f.0 as usize].symbol),
                _ => format!("{at} data"),
            });
            format!("{:?} {:?}", of.bytes, glue.collect::<Vec<_>>())
        }
        Some(other) => format!("{other:?}"),
        None => format!("{:?}", w.0),
    };
    let mut out = vec![];
    for list in p.statics.iter().filter(|s| s.is_glue_list()) {
        for at in (8..list.bytes.len()).step_by(16) {
            let words = [at, at + 8].map(|at| (word(list, at), pointed(list, at)));
            let [glue, of] = [&words[0], &words[1]].map(name);
            out.push(Collected { glue, of, words });
        }
    }
    out.sort_by(|a, b| a.glue.cmp(&b.glue));
    out
}

/// Makes `list` the entries of the cycle collector's list in `p`.
fn put_glue_list(p: &mut Program, list: &[Collected]) {
    for s in p.statics.iter_mut().filter(|s| s.is_glue_list()) {
        s.bytes = (list.len() as u64).to_le_bytes().to_vec();
        s.relocs.clear();
        for (bytes, to) in list.iter().flat_map(|e| &e.words) {
            if let Some(to) = to {
                s.relocs.push((s.bytes.len() as u32, to.clone()));
            }
            s.bytes.extend(bytes);
        }
    }
}

/// `vir` with every aggregate, extern and static named by what it is rather than by its index,
/// and their own lines left out: a kept lowering adds new ones after its own and keeps those an
/// edit no longer uses, where a cold lowering numbers what it meets in order. (An aggregate names
/// the aggregates of its fields; one it is in is `agg^n`, n levels out.) Functions are named too, and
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
    let mut names = Names::new(defs);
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
        let line = fn_names(&names.spelled(line));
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
    // The functions each block names (past its own header).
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
    // From what others may call: functions left that call each other are unused too.
    let mut used: Vec<bool> = internal.iter().map(Option::is_none).collect();
    let mut left: Vec<usize> = (0..blocks.len()).filter(|&i| used[i]).collect();
    while let Some(j) = left.pop() {
        for &i in named[j].iter().filter_map(|n| at.get(n.as_str())).flatten() {
            if !std::mem::replace(&mut used[i], true) {
                left.push(i);
            }
        }
    }
    for (block, used) in blocks.iter_mut().zip(used) {
        if !used {
            *block = None;
        }
    }
    let mut blocks: Vec<String> = blocks.into_iter().flatten().collect();
    blocks.sort();
    blocks.concat()
}

/// A definition spelled longer than this is named by the hash of its text: a type of two of the
/// type below it, thirty levels deep, would be gigabytes spelled out.
const SPELLED: usize = 400;

/// The aggregates, externs and statics of a program by content.
struct Names {
    defs: HashMap<String, String>,
    /// The spelled ones, but for those spelled inside a cycle through themselves, whose text
    /// depends on where the cycle was entered.
    done: HashMap<String, String>,
    open: Vec<String>,
    /// How far out the cycles met since reach (`open.len()`: none).
    cycle: usize,
}

impl Names {
    fn new(defs: HashMap<String, String>) -> Names {
        Names {
            defs,
            done: HashMap::new(),
            open: vec![],
            cycle: usize::MAX,
        }
    }

    /// `text` with each `agg#N`, `extern#N` and `static#N` as what it is.
    fn spelled(&mut self, text: &str) -> String {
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
            out.push_str(&self.name(id, &id[..len - 1]));
            rest = &rest[i + len + digits..];
        }
    }

    fn name(&mut self, id: &str, kind: &str) -> String {
        if let Some(done) = self.done.get(id) {
            return done.clone();
        }
        if let Some(at) = self.open.iter().position(|o| o == id) {
            self.cycle = self.cycle.min(at);
            return format!("{kind}^{}", self.open.len() - at);
        }
        let Some(def) = self.defs.get(id).cloned() else {
            return id.to_string();
        };
        if def.starts_with(velt_vir::STATE_AGG_NAME) {
            // Code of a version before reaches the slots that it knew through the block as it was then.
            return format!("{kind}[{}]", velt_vir::STATE_AGG_NAME);
        }
        let (outer, depth) = (
            std::mem::replace(&mut self.cycle, usize::MAX),
            self.open.len(),
        );
        self.open.push(id.to_string());
        let mut text = self.spelled(&def);
        self.open.pop();
        if text.len() > SPELLED {
            let mut h = DefaultHasher::new();
            text.hash(&mut h);
            text = format!("{:016x}", h.finish());
        }
        let name = format!("{kind}[{text}]");
        // A cycle back to this one or into it is whole; one further out is not.
        if self.cycle >= depth {
            self.cycle = outer;
            self.done.insert(id.to_string(), name.clone());
        } else {
            self.cycle = self.cycle.min(outer);
        }
        name
    }
}

/// The names in the `fn[name]`s of `text`.
fn fns_named(text: &str) -> HashSet<String> {
    (text.split("fn[").skip(1))
        .filter_map(|t| Some(t.split_once(']')?.0.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::by_content;

    /// Types of two of the one below each, forty levels deep, and a type in a cycle: named shortly,
    /// whatever their numbers, and apart when one at the bottom differs.
    #[test]
    fn a_deep_type_is_named_by_content() {
        let program = |first: usize, leaf: &str| {
            let mut out = format!("agg#{first} L0 {{ {leaf}@0 }}\n");
            for i in 1..40 {
                let below = first + i - 1;
                out += &format!(
                    "agg#{} L{i} {{ agg#{below}@0, agg#{below}@8 }}\n",
                    first + i
                );
            }
            let (top, ring) = (first + 39, first + 40);
            out += &format!("agg#{ring} ring {{ ptr@0, agg#{ring}@8 }}\n");
            out + &format!(
                "fn#0 export main() -> unit {{\n  let _1: agg#{top}\n  let _2: agg#{ring}\n}}\n"
            )
        };
        let one = by_content(&program(0, "f64"));
        assert!(one.len() < 2000, "{} bytes", one.len());
        assert_eq!(one, by_content(&program(7, "f64")));
        assert_ne!(one, by_content(&program(0, "u64")));
    }
}
