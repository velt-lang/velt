//! Compares the lowered code of a program built whole with that of the same program built by units
//! (`velt build --emit vir`), function by function. What std's unit settled before the program
//! existed may leave a function open where the whole build knows more: a call through a table
//! instead of a direct one. The other way round is a fault: a direct call where the program has
//! an override, a promise about a parameter that the program's code breaks, a default argument
//! placed at a call though the program's override has another.
//!
//! A few differences look like one and are none; each is allowed by its own cause only
//! ([`Vir::excuse_promise`], [`Vir::excuse_calls`]).

use std::collections::{BTreeMap, BTreeSet};

/// What a function promises about the memory behind a parameter.
const PROMISES: [&str; 3] = ["readonly", "frozen", "noalias"];

/// The code of one program: its functions by symbol, and its module state.
#[derive(Default)]
pub struct Vir {
    pub fns: BTreeMap<String, Func>,
    /// The variables of its module state, by their place, each by its type's text.
    variables: Vec<String>,
    /// The places of those that code reads or writes, besides what sets the state up and drops it.
    touched: BTreeSet<usize>,
    /// Code takes the state as a whole, so that no variable can be told untouched.
    taken_whole: bool,
    /// The layout of each class's object, by the class.
    objects: BTreeMap<String, String>,
}

/// One function.
#[derive(Default)]
pub struct Func {
    /// The promises about each parameter that is a pointer (`_0`).
    promises: BTreeMap<String, BTreeSet<&'static str>>,
    /// The functions it calls directly, by symbol.
    direct: BTreeSet<String>,
    /// How many calls it makes through a value: a table's entry, a closure.
    pub indirect: usize,
    /// Its calls in order: what is called (`*` through a value), and the arguments, a constant as
    /// what it is and anything else as `_`.
    calls: Vec<(String, Vec<String>)>,
    body: Vec<String>,
}

/// `fn#7 internal _V4main() -> unit {`: the number and the symbol.
fn header(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("fn#")?;
    let (number, rest) = rest.split_once(' ')?;
    let (_, rest) = rest.split_once(' ')?;
    Some((number, rest.split_once('(')?.0))
}

/// `param _0: ptr [readonly nonnull] // value`: the parameter and its promises. None of the place for
/// the result (`ret.out`), the caller's own fresh memory: a function has one where it may throw,
/// which units assume of more functions.
fn param(line: &str) -> Option<(String, BTreeSet<&'static str>)> {
    let rest = line.trim_start().strip_prefix("param ")?;
    let (name, rest) = rest.split_once(':')?;
    if line.ends_with("// ret.out") {
        return Some((name.to_string(), BTreeSet::new()));
    }
    let attrs = rest.split_once('[').and_then(|(_, r)| r.split_once(']'));
    let attrs: Vec<&str> = attrs.map_or(vec![], |(a, _)| a.split(' ').collect());
    let has = PROMISES.into_iter().filter(|p| attrs.contains(p)).collect();
    Some((name.to_string(), has))
}

/// `static#12 align=1 "text"`: the number and the text.
fn static_text(line: &str) -> Option<(&str, &str)> {
    let (number, rest) = line.strip_prefix("static#")?.split_once(' ')?;
    Some((number, rest.split_once('"')?.1.rsplit_once('"')?.0))
}

/// The parts of `list` between its commas, but for those in brackets.
fn parts(list: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (vec![], 0, 0);
    for (at, c) in list.char_indices() {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(list[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    let last = list[from..].trim();
    out.extend(Some(last).filter(|l| !l.is_empty()));
    out
}

/// Where the bracket that `text` starts with closes.
fn closes(text: &str) -> Option<usize> {
    let mut depth = 0;
    text.char_indices().find_map(|(at, c)| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(at)
    })
}

/// `agg#50 ns::C object size=8 align=8 { ptr@0 }`: the class and its layout.
fn object(line: &str) -> Option<(String, String)> {
    let (_, rest) = line.strip_prefix("agg#")?.split_once(' ')?;
    let (class, layout) = rest.split_once(" object size=")?;
    Some((class.to_string(), layout.to_string()))
}

/// Is `name` (`_1`) in `line`, and not only the start of a longer one (`_12`)?
fn names(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        let end = line[at + name.len()..].chars().next();
        !end.is_some_and(|c| c.is_ascii_digit())
    })
}

impl Vir {
    pub fn of(text: &str) -> Vir {
        let symbols: BTreeMap<&str, &str> = text.lines().filter_map(header).collect();
        let texts: BTreeMap<&str, &str> = text.lines().filter_map(static_text).collect();
        let mut out = Vir::default();
        let mut now: Option<(String, Func)> = None;
        for line in text.lines() {
            if let Some((_, symbol)) = header(line) {
                now = Some((symbol.to_string(), Func::default()));
                continue;
            }
            let Some((_, f)) = &mut now else {
                out.objects.extend(object(line));
                continue;
            };
            if line == "}" {
                let (symbol, mut f) = now.take().expect("a function is open");
                f.calls = f.calls_in_order(&symbols, &texts);
                out.fns.insert(symbol, f);
                continue;
            }
            if let Some((name, has)) = param(line) {
                f.promises.insert(name, has);
                continue;
            }
            if let Some((_, call)) = line.split_once("call ") {
                if call.starts_with('(') {
                    f.indirect += 1;
                } else if let Some(rest) = call.strip_prefix("fn#") {
                    let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
                    f.direct
                        .extend(symbols.get(number.as_str()).map(|s| s.to_string()));
                }
            }
            f.body.push(line.trim().to_string());
        }
        out.find_module_state(text);
        out
    }

    /// The module state's variables, and which of them code uses (`(*_3 as agg#7).1`, where `agg#7`
    /// is the state's type, which `_Gmodule_init` fills and `_Gmodule_drop` drops).
    fn find_module_state(&mut self, text: &str) {
        let of_state = |symbol: &str| symbol.starts_with("_Gmodule_");
        let state = (self.fns.iter())
            .filter(|(s, _)| s.starts_with("_Gmodule_init") || *s == "_Gmodule_drop")
            .flat_map(|(_, f)| &f.body)
            .find_map(|l| Some(l.split_once("(*_0 as agg#")?.1.split_once(')')?.0));
        let Some(state) = state.map(str::to_string) else {
            return;
        };
        let start = format!("agg#{state} ");
        let types: BTreeMap<&str, &str> = (text.lines())
            .filter_map(|l| l.strip_prefix("agg#")?.split_once(' '))
            .collect();
        let line = text.lines().find(|l| l.starts_with(&start)).unwrap_or("");
        let fields = line.rsplit_once('{').map_or("", |(_, f)| f);
        self.variables = (fields.trim_end_matches('}').split(','))
            .filter_map(|f| f.trim().split_once('@').map(|(t, _)| t))
            .map(
                |t| match t.strip_prefix("agg#").and_then(|n| types.get(n)) {
                    Some(named) => named.split(" { ").next().unwrap_or(named).to_string(),
                    None => t.to_string(),
                },
            )
            .collect();
        let used = format!(" as agg#{state})");
        for f in self
            .fns
            .iter()
            .filter(|(s, _)| !of_state(s))
            .map(|(_, f)| f)
        {
            for after in f.body.iter().flat_map(|l| l.split(&used).skip(1)) {
                let place = after.strip_prefix('.').map(|r| {
                    let end = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
                    r[..end].parse::<usize>()
                });
                match place {
                    Some(Ok(place)) => _ = self.touched.insert(place),
                    _ => self.taken_whole = true,
                }
            }
        }
    }

    /// Has the module state of `whole` variables more than this one's, all of them untouched by code?
    /// Those are of std's modules that the program links and doesn't use. What only such a variable
    /// could reach, nothing reaches while a function runs.
    fn only_unused_variables_more(&self, whole: &Vir) -> bool {
        let mut left: Vec<&String> = self.variables.iter().collect();
        let mut used = whole.touched.iter().map(|&p| whole.variables.get(p));
        let known = used.all(|t| {
            let at = left.iter().position(|l| Some(*l) == t);
            at.map(|at| left.remove(at)).is_some()
        });
        whole.variables.len() > self.variables.len() && !whole.taken_whole && known
    }

    /// What of this program, built by units, is more closed than in `whole`: a line each.
    pub fn faults(&self, whole: &Vir) -> Vec<String> {
        let mut out = vec![];
        for (symbol, f) in &self.fns {
            // Named by the places of the variables it sets, which are others where the whole build
            // has one more: not the same function then.
            let by_place = symbol.starts_with("_Gmodule_init_");
            if by_place && self.variables.len() != whole.variables.len() {
                continue;
            }
            let Some(w) = whole.fns.get(symbol) else {
                continue;
            };
            if f.indirect < w.indirect && !self.excuse_calls(whole, symbol, (f, w)) {
                out.push(format!(
                    "{symbol}: {} calls through a value, {} in the whole build",
                    f.indirect, w.indirect
                ));
            }
            for (callee, at, here, there) in f.other_arguments(w) {
                out.push(format!(
                    "{symbol}: gives {callee} `{here}` as argument {at}, the whole build `{there}`"
                ));
            }
            for (name, has) in &f.promises {
                let known = w.promises.get(name);
                let more: Vec<&str> = (has.iter().copied())
                    .filter(|p| !known.is_some_and(|k| k.contains(p)))
                    .filter(|p| !self.excuse_promise(whole, (f, w), name, p))
                    .collect();
                if !more.is_empty() {
                    out.push(format!(
                        "{symbol}: promises `{}` of {name}, the whole build only `{}`",
                        more.join(" "),
                        known.map_or(String::new(), |k| k
                            .iter()
                            .copied()
                            .collect::<Vec<_>>()
                            .join(" "))
                    ));
                }
            }
        }
        out
    }

    /// How many calls go through a value here that are direct in `whole`: right, and slower.
    pub fn more_open(&self, whole: &Vir) -> usize {
        let more = |(symbol, f): (&String, &Func)| {
            let w = whole.fns.get(symbol)?;
            Some(f.indirect.saturating_sub(w.indirect))
        };
        self.fns.iter().filter_map(more).sum()
    }

    /// Is promise `p` of parameter `name`, which only units make, no fault?
    /// - The whole build's module state has a variable more, which none of its code touches: what may
    ///   be reached through module state is not `frozen` and not `noalias` (velt_vir
    ///   `boxing/module_reach.rs`). `readonly` doesn't hang on it.
    /// - The whole build takes the value over, and units take a copy of it: whole moves all of it
    ///   out of the parameter and writes nothing through it, units hand it to one call more.
    /// - Units take the parameter as one the function changes, whole as one it reads: `noalias`
    ///   stands for that, and the caller lends it out alone.
    fn excuse_promise(&self, whole: &Vir, (f, w): (&Func, &Func), name: &str, p: &str) -> bool {
        let has = |f: &Func, p: &str| f.promises.get(name).is_some_and(|h| h.contains(p));
        let slot = p != "readonly" && self.only_unused_variables_more(whole);
        let same_but = has(f, "readonly") == has(w, "readonly");
        let copied = !has(w, "noalias") && w.moves_out(name) && f.hands_on(name) > w.hands_on(name);
        let changed = p == "noalias" && has(w, "readonly") && !has(f, "readonly");
        slot && same_but || copied || changed
    }

    /// Are the calls through a value that `f` has less than `w` no fault?
    /// - `f` calls directly what the whole build has inlined into it, and that function makes them.
    /// - `f` traces a proxy, which tests its target for each class whose objects have no table, and
    ///   by units more classes have one: their objects are traced through it (glue/trace_dyn.rs).
    /// - `f` compares function values, which looks behind a wrapper only where the program makes one
    ///   (`Boxing::fn_wrappers`): the whole build has the code for that, this program has none.
    /// - `w` also reads an object's extra keys from the object they came from, to which the pointer
    ///   leads directly, marked by a tag in it (velt_vir `extra_tags.rs`), and this program takes such
    ///   a tag off nowhere. One with locks has no tags, and by units std's locks count; what sets a tag
    ///   and what reads one ask the same (`Cx::extra_tags`).
    fn excuse_calls(&self, whole: &Vir, symbol: &str, (f, w): (&Func, &Func)) -> bool {
        let missing = w.indirect - f.indirect;
        let inlined = f.direct.difference(&w.direct);
        let there: usize = inlined
            .filter(|s| !whole.fns.contains_key(*s))
            .filter_map(|s| self.fns.get(s))
            .map(|g| g.indirect)
            .sum();
        let traces = symbol.starts_with("_Gtrace_") && symbol.ends_with("proxy_3a_3aProxy");
        let compares = symbol.starts_with("_Ganysame_") || symbol.starts_with("_Ganyhash_");
        let wraps = |v: &Vir| v.fns.contains_key("_Gfn_root");
        there >= missing
            || traces && self.more_tables(whole) >= missing
            || compares && missing == 1 && wraps(whole) && !wraps(self)
            || w.untags() && !self.fns.values().any(Func::untags)
    }

    /// How many classes have a table in their objects here, and none in `whole`, whose objects have
    /// no field at all.
    fn more_tables(&self, whole: &Vir) -> usize {
        let table = |(class, layout): &(&String, &String)| {
            let bare = whole
                .objects
                .get(*class)
                .is_some_and(|l| l.starts_with("1 "));
            bare && layout.starts_with("8 ") && layout.contains("{ ptr@0 }")
        };
        self.objects.iter().filter(table).count()
    }
}

impl Func {
    /// [`Func::calls`], from the body.
    fn calls_in_order(
        &self,
        symbols: &BTreeMap<&str, &str>,
        texts: &BTreeMap<&str, &str>,
    ) -> Vec<(String, Vec<String>)> {
        let mut values: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (to, value) in self.body.iter().filter_map(|l| l.split_once(" = ")) {
            values.entry(to).or_default().push(value);
        }
        let only = |of: &str| match values.get(of).map(Vec::as_slice) {
            Some([one]) => Some(*one),
            _ => None,
        };
        // A constant, or a variable that is only ever that one; a text also by its address.
        let constant = |arg: &str| {
            let value = only(arg).unwrap_or(arg);
            let value = value.strip_prefix('&').and_then(only).unwrap_or(value);
            // A text is `agg#0 { _3, 4_u64, 0_u64 }` of `_3 = static#3`.
            let first = value.split_once("{ ").map_or(value, |(_, r)| r);
            let first = first.split(',').next().unwrap_or(first);
            let first = only(first).unwrap_or(first);
            if let Some(number) = first.strip_prefix("static#") {
                return format!("\"{}\"", texts.get(number).unwrap_or(&""));
            }
            let is = value.starts_with(|c: char| c.is_ascii_digit() || c == '-')
                || matches!(value, "true" | "false" | "inf_f64" | "-inf_f64" | "nan_f64");
            if is {
                value.to_string()
            } else {
                "_".to_string()
            }
        };
        let call = |line: &String| {
            let (_, call) = line.split_once("call ")?;
            let (callee, args) = if call.starts_with('(') {
                ("*".to_string(), &call[closes(call)? + 1..])
            } else {
                let (callee, _) = call.split_once('(')?;
                let args = &call[callee.len()..];
                let number = callee.split(' ').next()?.strip_prefix("fn#");
                let known = number.and_then(|n| symbols.get(n)).copied();
                (
                    known.unwrap_or(callee.split(' ').next_back()?).to_string(),
                    args,
                )
            };
            let args = parts(&args[1..closes(args)?]);
            Some((callee, args.into_iter().map(constant).collect()))
        };
        self.body.iter().filter_map(call).collect()
    }

    /// The constant arguments that differ from those of `whole`, where both make the same calls:
    /// what is called, the argument, and both constants. Not the sizes a heap function is given,
    /// which follow the layout, nor numbers of the program's own tables given to glue (`_G…`).
    fn other_arguments<'a>(&'a self, whole: &'a Func) -> Vec<(&'a str, usize, &'a str, &'a str)> {
        let same = self.calls.len() == whole.calls.len()
            && (self.calls.iter().zip(&whole.calls)).all(|(a, b)| a.0 == b.0);
        if !same {
            return vec![];
        }
        let mut out = vec![];
        for ((callee, here), (_, there)) in self.calls.iter().zip(&whole.calls) {
            if callee.contains("P4heapN") || callee.starts_with("_G") {
                continue;
            }
            for (at, (a, b)) in here.iter().zip(there).enumerate() {
                if a != b && a != "_" && b != "_" {
                    out.push((callee.as_str(), at, a.as_str(), b.as_str()));
                }
            }
        }
        out
    }

    /// Does it take the tag off a pointer to the object that extra keys came from?
    fn untags(&self) -> bool {
        (self.body.iter()).any(|l| l.contains(" = bitand ") && l.ends_with(", -8_u64"))
    }

    /// Is all of what `name` points to read at once, and nothing written through it?
    fn moves_out(&self, name: &str) -> bool {
        let through = format!("(*{name} as ");
        // `(*_1 as agg#0)` itself, not a part of it (`(*_1 as agg#0).1`).
        let all_of_it = |right: &str| {
            right.split(&through).skip(1).any(|after| {
                let end = after.split_once(')').map(|(_, r)| r);
                end.is_some_and(|r| !r.starts_with('.'))
            })
        };
        let set = |l: &String| {
            let (to, right) = l.split_once(" = ")?;
            Some((to.starts_with(&through), all_of_it(right)))
        };
        let sets: Vec<(bool, bool)> = self.body.iter().filter_map(set).collect();
        !sets.iter().any(|(written, _)| *written) && sets.iter().any(|(_, moved)| *moved)
    }

    /// How many calls get `name` itself.
    fn hands_on(&self, name: &str) -> usize {
        let calls = self.body.iter().filter_map(|l| l.split_once("call "));
        calls.filter(|(_, c)| names(c, name)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::Vir;

    /// A function `_f` of one parameter with `attrs`, and `body`.
    fn one(attrs: &str, body: &str) -> String {
        format!("fn#1 internal _f(ptr) -> unit {{\n  param _0: ptr [{attrs} nonnull] // v\n  bb0:\n{body}    return ()\n}}\n")
    }

    /// Module state of `n` variables, and a function that touches those at `used`.
    fn state(n: usize, used: &[usize]) -> String {
        let types: Vec<String> = (0..n).map(|i| format!("ptr@{}", i * 8)).collect();
        let set = (0..n).map(|i| format!("    (*_0 as agg#3).{i} = 0_ptr\n"));
        let touch = used
            .iter()
            .map(|i| format!("    _{} = (*_1 as agg#3).{i}\n", i + 2));
        format!(
            "agg#3 tuple size={} align=8 {{ {} }}\nfn#9 internal _Gmodule_init(ptr) -> unit {{\n  bb0:\n{}}}\nfn#8 internal _user() -> unit {{\n  bb0:\n{}}}\n",
            n * 8,
            types.join(", "),
            set.collect::<String>(),
            touch.collect::<String>()
        )
    }

    fn faults(units: &str, whole: &str) -> usize {
        Vir::of(units).faults(&Vir::of(whole)).len()
    }

    #[test]
    fn a_direct_call_instead_of_one_through_a_table_is_a_fault() {
        let through = one("", "    call (_2: fn(ptr) -> unit)(_0) -> bb1\n");
        let direct = one("", "    call fn#2(_0) -> bb1\n");
        let callee = "fn#2 internal _g(ptr) -> unit {\n  bb0:\n    return ()\n}\n";
        assert_eq!(faults(&(direct.clone() + callee), &through), 1);
        assert_eq!(faults(&through, &direct), 0);
        assert_eq!(Vir::of(&through).more_open(&Vir::of(&direct)), 1);
        // What the whole build inlined makes the call, one function further.
        let makes = "fn#2 internal _g(ptr) -> unit {\n  bb0:\n    call (_1: fn(ptr) -> unit)(_0) -> bb1\n}\n";
        assert_eq!(faults(&(direct.clone() + makes), &through), 0);
        // Not when the whole build has that function too: it calls the table beside it.
        assert_eq!(faults(&(direct + makes), &(through + makes)), 1);
    }

    #[test]
    fn a_constant_argument_that_differs_is_a_fault() {
        let callee = "fn#2 internal _step(ptr, f64) -> unit {\n  bb0:\n    return ()\n}\n";
        let direct = |n: &str| one("", &format!("    call fn#2 _step(_0, {n}) -> bb1\n")) + callee;
        assert_eq!(faults(&direct("2.0_f64"), &direct("3.0_f64")), 1);
        assert_eq!(faults(&direct("2.0_f64"), &direct("2.0_f64")), 0);
        // In a variable of its own, and through a value.
        let held = "    _5 = 3.0_f64\n    call (_2: fn(ptr, f64) -> unit)(_0, _5) -> bb1\n";
        let through = |n: &str| {
            one(
                "",
                &format!("    call (_2: fn(ptr, f64) -> unit)(_0, {n}) -> bb1\n"),
            )
        };
        assert_eq!(faults(&through("2.0_f64"), &one("", held)), 1);
        assert_eq!(faults(&through("3.0_f64"), &one("", held)), 0);
        // A text, by what it says and not by its number.
        let text = |at: u32, t: &str| {
            format!("static#{at} align=1 \"{t}\"\n") + &direct(&format!("static#{at}"))
        };
        assert_eq!(faults(&text(3, "a"), &text(8, "a")), 0);
        assert_eq!(faults(&text(3, "a"), &text(3, "b")), 1);
        let built = |t: &str| {
            let body = "    _5 = static#3\n    _6 = agg#0 { _5, 1_u64, 0_u64 }\n    _7 = &_6\n    call fn#2 _step(_0, _7) -> bb1\n";
            format!("static#3 align=1 \"{t}\"\n") + &one("", body) + callee
        };
        assert_eq!(faults(&built("a"), &built("b")), 1);
        assert_eq!(faults(&built("a"), &built("a")), 0);
        // A size follows the layout.
        let heap = |n: &str| {
            one(
                "",
                &format!("    call fn#7 _V4langP4heapN8heapFree(_0, {n}) -> bb1\n"),
            )
        };
        assert_eq!(faults(&heap("72_u64"), &heap("80_u64")), 0);
    }

    #[test]
    fn a_proxy_s_trace_leaves_out_only_classes_that_have_a_table() {
        let trace = |calls: usize| {
            let call = "    call (_1: fn(ptr) -> unit)(_0) -> bb1\n".repeat(calls);
            format!("fn#4 internal _Gtrace_9m_3a_3aproxy_3a_3aProxy(ptr) -> unit {{\n  bb0:\n{call}}}\n")
        };
        let (bare, table) = (
            "agg#1 m::C object size=1 align=1 {  }\n",
            "agg#1 m::C object size=8 align=8 { ptr@0 }\n",
        );
        let of = |class: &str, calls| class.to_string() + &trace(calls);
        assert_eq!(faults(&of(table, 1), &of(bare, 2)), 0);
        assert_eq!(faults(&of(table, 1), &of(bare, 3)), 1);
        assert_eq!(faults(&of(bare, 1), &of(bare, 2)), 1);
        assert_eq!(faults(&of(table, 1), &of(table, 2)), 1);
    }

    #[test]
    fn functions_are_compared_as_they_are_only_where_none_is_wrapped() {
        let same = |calls: &str| {
            format!("fn#4 internal _Ganysame_4void(ptr) -> bool {{\n  bb0:\n{calls}}}\n")
        };
        let test = same("    _1 = call (_2: fn(ptr) -> bool)(_0) -> bb1\n");
        let root = "fn#5 internal _Gfn_root(ptr) -> ptr {\n  bb0:\n    return ()\n}\n";
        assert_eq!(faults(&same(""), &(test.clone() + root)), 0);
        // The program makes a wrapper by units too, or the whole build none.
        assert_eq!(faults(&(same("") + root), &(test.clone() + root)), 1);
        assert_eq!(faults(&same(""), &test), 1);
    }

    #[test]
    fn extra_keys_are_read_through_a_tag_only_where_the_program_has_some() {
        let keys = |tag: &str| {
            let calls = match tag {
                "" => "",
                _ => "    call (_1: fn(ptr) -> ptr)(_0) -> bb1\n",
            };
            format!("fn#4 internal _Ganykeys_1a(ptr) -> unit {{\n  bb0:\n{tag}{calls}}}\n")
        };
        let whole = keys("    _2 = bitand _1, -8_u64\n");
        assert_eq!(faults(&keys(""), &whole), 0);
        // Another function of the program does read one: this one should too.
        let other =
            "fn#5 internal _Gdrop_1a(ptr) -> unit {\n  bb0:\n    _2 = bitand _1, -8_u64\n}\n";
        assert_eq!(faults(&(keys("") + other), &whole), 1);
        // The whole build's call has nothing to do with a tag.
        let plain = keys("    nop\n");
        assert_eq!(faults(&keys(""), &plain), 1);
    }

    #[test]
    fn a_promise_only_units_make_is_a_fault() {
        assert_eq!(faults(&one("readonly frozen", ""), &one("noalias", "")), 1);
        assert_eq!(faults(&one("frozen readonly", ""), &one("readonly", "")), 1);
        assert_eq!(faults(&one("readonly", ""), &one("readonly frozen", "")), 0);
    }

    #[test]
    fn a_variable_of_module_state_more_excuses_what_hangs_on_it_alone() {
        let (units, whole) = (state(1, &[0]), state(2, &[1]));
        let frozen = one("readonly frozen", "") + &units;
        assert_eq!(faults(&frozen, &(one("readonly", "") + &whole)), 0);
        assert_eq!(faults(&frozen, &(one("readonly", "") + &units)), 1);
        // The whole build's code uses the variable units leave out, or takes the state as a whole.
        let both = one("readonly", "") + &state(2, &[0, 1]);
        assert_eq!(faults(&frozen, &both), 1);
        let taken = both.replace("_2 = (*_1 as agg#3).0", "_2 = (*_1 as agg#3)");
        assert_eq!(
            faults(&frozen, &taken.replace("_3 = (*_1 as agg#3).1", "nop")),
            1
        );
        // The whole build has the parameter changed: no variable of module state is why.
        assert_eq!(faults(&frozen, &(one("noalias", "") + &whole)), 1);
        assert_eq!(faults(&frozen, &(one("", "") + &whole)), 1);
    }

    #[test]
    fn a_copy_of_what_the_whole_build_moves_out_is_no_fault() {
        let copies = one("readonly frozen", "    call fn#2(_0, _1) -> bb1\n");
        let moves = one("", "    _1 = (*_0 as agg#0)\n");
        assert_eq!(faults(&copies, &moves), 0);
        // Only read by units as well: nothing says that a copy was made.
        assert_eq!(faults(&one("readonly frozen", ""), &moves), 1);
        // The whole build writes it, or loads only a part of it.
        let writes = "    _1 = (*_0 as agg#0)\n    (*_0 as agg#0).1 = 0_u64\n";
        assert_eq!(faults(&copies, &one("", writes)), 1);
        assert_eq!(faults(&copies, &one("", "    _1 = (*_0 as agg#0).1\n")), 1);
    }

    #[test]
    fn a_parameter_units_take_as_changed_is_lent_out_alone() {
        assert_eq!(faults(&one("noalias", ""), &one("readonly frozen", "")), 0);
        assert_eq!(faults(&one("noalias", ""), &one("", "")), 1);
        // The place for the result is the caller's own.
        let out = one("noalias", "").replace("// v", "// ret.out");
        assert_eq!(faults(&out, &one("", "")), 0);
    }
}
