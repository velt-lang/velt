//! What LLVM finds out about a function it compiles, for the declarations of it in other programs: that it
//! doesn't return, unwinds nothing, reads no memory but its arguments', keeps no pointer it is given. In one
//! module LLVM sees as much itself; from a bare declaration it knows nothing, and a loop that calls the
//! function keeps and reloads more than it has to (`bench/stdport/bytes_utf8`: 13 % more instructions).
//!
//! The facts are of the code of one object, so they go with the object alone (veltc `std_cache/carried.rs`).
//! They are written as LLVM's attributes, of which [`of_function`] and [`of_params`] keep those that every
//! clang the backend takes can read: another clang may read them than wrote them.

use velt_vir::vir::ObjectFacts;

/// The facts that are a word for a function.
const WORDS: &[&str] = &[
    "cold",
    "mustprogress",
    "nofree",
    "norecurse",
    "noreturn",
    "nosync",
    "nounwind",
    "willreturn",
];

/// The facts about the function named `symbol` in `ir`, a module as LLVM printed it once optimized.
pub(crate) fn of(ir: &str, symbol: &str) -> Option<ObjectFacts> {
    let names = [format!(" @{symbol}("), format!(" @\"{symbol}\"(")];
    let after = |line: &'_ str| {
        let at = names.iter().find_map(|n| Some(line.find(n)? + n.len()))?;
        Some(at)
    };
    let line = (ir.lines()).find(|l| l.starts_with("define ") && after(l).is_some())?;
    let rest = &line[after(line)?..];
    let end = closing(rest)?;
    let params = split(&rest[..end], ',').map(of_param).collect();
    let attrs = rest[end + 1..].trim_end_matches('{');
    // The function's attributes are in groups (`#3`), defined at the end of the module.
    let mut words = vec![];
    for word in split(attrs, ' ') {
        match word.starts_with('#') {
            true => {
                let head = format!("attributes {word} = {{ ");
                let group = ir.lines().find_map(|l| l.strip_prefix(&head))?;
                words.extend(split(group.trim_end_matches('}'), ' '));
            }
            false => words.push(word),
        }
    }
    let function = (words.iter()).filter_map(|w| of_function(w));
    Some(ObjectFacts {
        function: function.collect::<Vec<_>>().join(" "),
        params,
    })
}

/// Where the parenthesis `text` is in closes.
fn closing(text: &str) -> Option<usize> {
    let mut open = 1;
    text.char_indices().find_map(|(i, c)| {
        open += i32::from(c == '(') - i32::from(c == ')');
        (open == 0).then_some(i)
    })
}

/// The parts of `text` between the `at`s outside parentheses and quotes, without the empty ones.
fn split(text: &str, at: char) -> impl Iterator<Item = &str> {
    let (mut open, mut quoted) = (0, false);
    text.split(move |c: char| {
        open += i32::from(c == '(') - i32::from(c == ')');
        quoted ^= c == '"';
        c == at && open == 0 && !quoted
    })
    .map(str::trim)
    .filter(|part| !part.is_empty())
}

/// A function's attribute, if it is one of the facts.
fn of_function(word: &str) -> Option<String> {
    match word
        .strip_prefix("memory(")
        .and_then(|m| m.strip_suffix(')'))
    {
        Some(memory) => of_memory(memory),
        None => WORDS.contains(&word).then(|| word.to_string()),
    }
}

/// What memory a function touches, without the places an older LLVM has no name for: each says that the
/// function does less there than elsewhere, or nothing is left of it.
fn of_memory(memory: &str) -> Option<String> {
    let mut kept = vec![];
    for part in split(memory, ',') {
        match part.split_once(": ") {
            None | Some(("argmem" | "inaccessiblemem", _)) => kept.push(part),
            Some((_, "none")) => {}
            Some(_) => return None,
        }
    }
    (!kept.is_empty()).then(|| format!("memory({})", kept.join(", ")))
}

/// A parameter's facts, each after a space.
fn of_param(param: &str) -> String {
    let fact = |word| match word {
        // Its name in every LLVM so far; newer ones print it `captures(none)`.
        "captures(none)" | "nocapture" => Some(" nocapture"),
        "readonly" => Some(" readonly"),
        "readnone" => Some(" readnone"),
        "writeonly" => Some(" writeonly"),
        _ => None,
    };
    split(param, ' ').filter_map(fact).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IR: &str = r#"
define hidden i64 @other(ptr nocapture %0) #0 {
define hidden noundef range(i64 1, 0) i64 @"a$b"(ptr nonnull readonly captures(none) dereferenceable(24) %p0, i64 range(i64 0, 9) %p1, ptr noalias writeonly captures(ret: address) initializes((0, 8), (16, 24)) %p2) local_unnamed_addr #1 {
attributes #0 = { nounwind }
attributes #1 = { cold mustprogress nofree noinline nounwind willreturn memory(read, argmem: readwrite, inaccessiblemem: none, target_mem0: none) uwtable "probe-stack"="inline-asm" }
"#;

    #[test]
    fn a_function_s_facts_are_those_every_clang_reads() {
        let facts = of(IR, "a$b").unwrap();
        assert_eq!(
            facts.function,
            "cold mustprogress nofree nounwind willreturn \
             memory(read, argmem: readwrite, inaccessiblemem: none)"
        );
        assert_eq!(facts.params, [" readonly nocapture", "", " writeonly"]);
        assert_eq!(of(IR, "other").unwrap().function, "nounwind");
        assert!(of(IR, "b").is_none());
    }

    /// A place only a newer LLVM names may be left out where the function does nothing there: what is left
    /// says more of it. Where it does something, leaving it out would say that it does not.
    #[test]
    fn memory_is_never_said_to_be_touched_less_than_it_is() {
        let memory = |m| of_function(&format!("memory({m})"));
        assert_eq!(memory("none").as_deref(), Some("memory(none)"));
        assert_eq!(
            memory("write, target_mem1: none").as_deref(),
            Some("memory(write)")
        );
        assert_eq!(memory("argmem: read, errnomem: write"), None);
        assert_eq!(memory("target_mem1: none"), None);
        assert_eq!(of_function("noinline"), None);
    }
}
