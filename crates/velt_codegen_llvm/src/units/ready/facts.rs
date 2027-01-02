//! What LLVM found out about a function it compiled: its attributes after optimization, which a module
//! that only declares the function, or has a copy of its body to inline, is told. LLVM infers them
//! for the functions a module defines and for no other.

use velt_vir::vir;

use crate::types::global_name;

/// A function's attributes as LLVM prints them: of its result, of each parameter, its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    ret: Vec<String>,
    params: Vec<Vec<String>>,
    function: Vec<String>,
}

/// The attributes taken, by the word before any `(`. They say what the function does, or what its
/// callers give it in any case; how it is to be compiled is its module's.
const OF_FUNCTION: &[&str] = &[
    "cold",
    "memory",
    "mustprogress",
    "nofree",
    "noreturn",
    "norecurse",
    "nosync",
    "nounwind",
    "willreturn",
];
const OF_VALUE: &[&str] = &[
    "align",
    "captures",
    "dereferenceable",
    "dereferenceable_or_null",
    "initializes",
    "noalias",
    "nofree",
    "nonnull",
    "noundef",
    "range",
    "readnone",
    "readonly",
    "returned",
    "writeonly",
];

impl Facts {
    /// Those of function `symbol` in the optimized module `ir`. (LLVM quotes a name that needs it.)
    pub(crate) fn of(ir: &str, symbol: &str) -> Option<Facts> {
        let quoted = format!("@\"{symbol}\"(");
        let call = match ir.contains(&quoted) {
            true => quoted,
            false => format!("@{symbol}("),
        };
        let line = (ir.lines()).find(|l| l.starts_with("define ") && l.contains(&call))?;
        let (ret, params, after) = parts(line, &call)?;
        let group = words(after).into_iter().find(|w| w.starts_with('#'))?;
        let group = ir.lines().find_map(|l| {
            l.strip_prefix("attributes ")?
                .strip_prefix(group.as_str())?
                .strip_prefix(" = {")
        })?;
        Some(Facts {
            ret: taken(ret, OF_VALUE),
            params: list(params)
                .into_iter()
                .map(|p| taken(p, OF_VALUE))
                .collect(),
            function: taken(group, OF_FUNCTION),
        })
    }

    /// Function attribute `attribute` alone, for a function of `params` parameters.
    pub(crate) fn of_function(attribute: &str, params: usize) -> Facts {
        Facts {
            function: vec![attribute.into()],
            params: vec![vec![]; params],
            ret: vec![],
        }
    }

    /// The `define` or `declare` line `line` of function `name` with these facts.
    pub(crate) fn told(&self, line: &str, name: &str) -> Option<String> {
        let call = format!("{name}(");
        let (ret, params, after) = parts(line, &call)?;
        let params = list(params);
        if params.len() != self.params.len() {
            return None;
        }
        // The result's attributes stand before its type, the last word.
        let (head, ty) = split_last(ret)?;
        let ret = format!("{} {ty}", with(head, &self.ret));
        let params: Vec<String> = (params.iter().zip(&self.params))
            .map(|(p, facts)| {
                let (head, name) = match split_last(p) {
                    Some((head, name)) if name.starts_with('%') => (head, name),
                    _ => (*p, ""),
                };
                format!("{} {name}", with(head, facts))
                    .trim_end()
                    .to_string()
            })
            .collect();
        Some(format!(
            "{ret} {call}{}) {}{after}",
            params.join(", "),
            self.function.join(" ")
        ))
    }

    pub(crate) fn to_text(&self) -> String {
        let mut lines = vec![self.ret.join("\t"), self.function.join("\t")];
        lines.extend(self.params.iter().map(|p| p.join("\t")));
        lines.join("\n")
    }

    pub(crate) fn of_text(text: &str) -> Facts {
        let mut lines = (text.split('\n')).map(|l| {
            l.split('\t')
                .filter(|w| !w.is_empty())
                .map(String::from)
                .collect()
        });
        Facts {
            ret: lines.next().unwrap_or_default(),
            function: lines.next().unwrap_or_default(),
            params: lines.collect(),
        }
    }
}

/// `text`, the definition or declaration of function `i`, with what is known of it
/// (`units::Shared::facts`).
pub(crate) fn told(program: &vir::Program, facts: Option<&Facts>, i: usize, text: &str) -> String {
    let Some(facts) = facts else {
        return text.to_string();
    };
    let name = global_name(&program.funcs[i].symbol);
    let at = text.find("define ").unwrap_or(0);
    let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
    match facts.told(&text[at..end], &name) {
        Some(line) => format!("{}{line}{}", &text[..at], &text[end..]),
        None => text.to_string(),
    }
}

/// `head` (a type and attributes) with `facts`, each in place of one of the same word.
fn with(head: &str, facts: &[String]) -> String {
    let key = |w: &str| match w.split(['(', ' ']).next().unwrap_or(w) {
        "nocapture" => "captures".to_string(),
        word => word.to_string(),
    };
    let new: Vec<String> = facts.iter().map(|f| key(f)).collect();
    let mut out: Vec<String> = attributes(head)
        .into_iter()
        .filter(|w| !new.contains(&key(w)))
        .collect();
    out.extend(facts.iter().cloned());
    out.join(" ")
}

/// A line's text before the function's name, its parameters, and what follows them.
fn parts<'a>(line: &'a str, call: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let at = line.find(call)?;
    let rest = &line[at + call.len()..];
    let mut depth = 1;
    let end = rest.char_indices().find_map(|(i, c)| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    })?;
    Some((line[..at].trim_end(), &rest[..end], &rest[end + 1..]))
}

/// `text` cut where `at` is true and no bracket is open.
fn cut(text: &str, at: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut depth, mut from, mut out) = (0, 0, vec![]);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            c if depth == 0 && at(c) => {
                out.push(text[from..i].trim());
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(text[from..].trim());
    out.retain(|w| !w.is_empty());
    out
}

fn list(params: &str) -> Vec<&str> {
    cut(params, |c| c == ',')
}

fn words(text: &str) -> Vec<String> {
    cut(text, |c| c == ' ')
        .into_iter()
        .map(String::from)
        .collect()
}

fn split_last(text: &str) -> Option<(&str, &str)> {
    let last = cut(text, |c| c == ' ').pop()?;
    Some((text[..text.len() - last.len()].trim_end(), last))
}

/// The words of `text`, `align 8` one of them.
fn attributes(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in words(text) {
        match out.last_mut() {
            Some(last) if last == "align" => *last = format!("align {w}"),
            _ => out.push(w),
        }
    }
    out
}

fn taken(text: &str, of: &[&str]) -> Vec<String> {
    (attributes(text).into_iter())
        .filter(|w| w.split(['(', ' ']).next().is_some_and(|k| of.contains(&k)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IR: &str = "\
@x = global i8 0
define hidden noundef range(i64 0, 9) i64 @_Vf(ptr noalias noundef readonly align 8 captures(none) dereferenceable(24) %0, i8 zeroext %1) local_unnamed_addr #3 {
  ret i64 0
}
define void @\"a b\"() #4 {
  ret void
}
attributes #3 = { nofree norecurse nounwind memory(argmem: read, inaccessiblemem: none) \"target-cpu\"=\"x86-64\" }
attributes #4 = { noinline \"frame-pointer\"=\"all\" }
";

    #[test]
    fn a_declaration_says_what_llvm_found_out() {
        let facts = Facts::of(IR, "_Vf").unwrap();
        assert_eq!(Facts::of_text(&facts.to_text()), facts);
        let line =
            "declare hidden i64 @\"_Vf\"(ptr nocapture nonnull dereferenceable(8), i8 zeroext) #0";
        assert_eq!(
            facts.told(line, "@\"_Vf\"").unwrap(),
            "declare hidden noundef range(i64 0, 9) i64 @\"_Vf\"(ptr nonnull noalias noundef readonly \
             align 8 captures(none) dereferenceable(24), i8 zeroext) nofree norecurse nounwind \
             memory(argmem: read, inaccessiblemem: none) #0"
        );
        let line = "define available_externally hidden i64 @\"_Vf\"(ptr %p0, i8 zeroext %p1) #0 {";
        let told = facts.told(line, "@\"_Vf\"").unwrap();
        assert!(
            told.contains("dereferenceable(24) %p0, i8 zeroext %p1) nofree"),
            "{told}"
        );
        assert!(told.ends_with(" #0 {"), "{told}");
    }

    /// How a function is compiled is its module's own, and a function of other parameters is another.
    #[test]
    fn nothing_else_is_said() {
        let quoted = Facts::of(IR, "a b").unwrap();
        assert_eq!(quoted, Facts::of_text(&Facts::default().to_text()));
        assert_eq!(Facts::of(IR, "x"), None);
        let line = "declare hidden i64 @\"_Vf\"(ptr) #0";
        assert_eq!(Facts::of(IR, "_Vf").unwrap().told(line, "@\"_Vf\""), None);
    }
}
