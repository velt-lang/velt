//! Compares the lowered code of a program built whole with that of the same program built by units
//! (`velt build --emit vir`), function by function. What std's unit settled before the program
//! existed may leave a function open where the whole build knows more: a call through a table
//! instead of a direct one. The other way round is a fault: a direct call where the program has
//! an override, a promise about a parameter that the program's code breaks.
//!
//! A few differences look like one and are none; each is allowed by its own cause only
//! ([`Vir::excuse_promise`], [`Vir::excuse_calls`]).

use std::collections::{BTreeMap, BTreeSet};

/// What a function promises about the memory behind a parameter.
const PROMISES: [&str; 3] = ["readonly", "frozen", "noalias"];

/// The code of one program: its functions by symbol, and how many variables its module state has.
#[derive(Default)]
pub struct Vir {
    pub fns: BTreeMap<String, Func>,
    pub module_slots: usize,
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
    body: Vec<String>,
}

/// `fn#7 internal _V4main() -> unit {`: the number and the symbol.
fn header(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("fn#")?;
    let (number, rest) = rest.split_once(' ')?;
    let (_, rest) = rest.split_once(' ')?;
    Some((number, rest.split_once('(')?.0))
}

/// `param _0: ptr [readonly nonnull] // value`: the parameter and its promises.
fn param(line: &str) -> Option<(String, BTreeSet<&'static str>)> {
    let rest = line.trim_start().strip_prefix("param ")?;
    let (name, rest) = rest.split_once(':')?;
    let attrs = rest.split_once('[').and_then(|(_, r)| r.split_once(']'));
    let attrs: Vec<&str> = attrs.map_or(vec![], |(a, _)| a.split(' ').collect());
    let has = PROMISES.into_iter().filter(|p| attrs.contains(p)).collect();
    Some((name.to_string(), has))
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
                let (symbol, f) = now.take().expect("a function is open");
                if symbol == "_Gmodule_drop" {
                    out.module_slots = f.slots();
                }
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
        out
    }

    /// What of this program, built by units, is more closed than in `whole`: a line each.
    pub fn faults(&self, whole: &Vir) -> Vec<String> {
        let mut out = vec![];
        for (symbol, f) in &self.fns {
            let Some(w) = whole.fns.get(symbol) else {
                continue;
            };
            if f.indirect < w.indirect && !self.excuse_calls(whole, symbol, (f, w)) {
                out.push(format!(
                    "{symbol}: {} calls through a value, {} in the whole build",
                    f.indirect, w.indirect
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
    /// - The whole build has a variable of module state more, which nothing by units reads: what
    ///   may be reached through module state is not `frozen` and not `noalias`
    ///   (velt_vir `param_attrs.rs`). `readonly` doesn't hang on it.
    /// - The whole build takes the value over, and units take a copy of it: whole moves all of it
    ///   out of the parameter and writes nothing through it, units hand it to one call more.
    /// - Units take the parameter as one the function changes, whole as one it reads: `noalias`
    ///   stands for that, and the caller lends it out alone.
    fn excuse_promise(&self, whole: &Vir, (f, w): (&Func, &Func), name: &str, p: &str) -> bool {
        let has = |f: &Func, p: &str| f.promises.get(name).is_some_and(|h| h.contains(p));
        let slot = p != "readonly" && whole.module_slots > self.module_slots;
        let same_but = has(f, "readonly") == has(w, "readonly");
        let copied = !has(w, "noalias") && w.moves_out(name) && f.hands_on(name) > w.hands_on(name);
        let changed = p == "noalias" && has(w, "readonly") && !has(f, "readonly");
        slot && same_but || copied || changed
    }

    /// Are the calls through a value that `f` has less than `w` no fault?
    /// - `f` calls directly what the whole build has inlined into it, and that function makes them.
    /// - `f` traces a proxy, which tests its target for each class whose objects have no table, and
    ///   by units more classes have one: their objects are traced through it (glue/trace_dyn.rs).
    fn excuse_calls(&self, whole: &Vir, symbol: &str, (f, w): (&Func, &Func)) -> bool {
        let missing = w.indirect - f.indirect;
        let inlined = f.direct.difference(&w.direct);
        let there: usize = inlined
            .filter(|s| !whole.fns.contains_key(*s))
            .filter_map(|s| self.fns.get(s))
            .map(|g| g.indirect)
            .sum();
        let traces = symbol.starts_with("_Gtrace_") && symbol.ends_with("proxy_3a_3aProxy");
        there >= missing || traces && self.more_tables(whole) >= missing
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
    /// Of `_Gmodule_drop`: the variables of module state it drops, by their place in the state.
    fn slots(&self) -> usize {
        let state = |l: &String| {
            let (_, rest) = l.split_once("(*_0 as agg#")?;
            let (_, rest) = rest.split_once(").")?;
            let place: String = rest.chars().take_while(char::is_ascii_digit).collect();
            place.parse::<usize>().ok()
        };
        self.body
            .iter()
            .filter_map(state)
            .collect::<BTreeSet<_>>()
            .len()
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

    /// Module state with `n` variables.
    fn state(n: usize) -> String {
        let drops = (0..n).map(|i| format!("    _{} = (*_0 as agg#3).{i}\n", i + 1));
        format!(
            "fn#9 internal _Gmodule_drop(ptr) -> unit {{\n  param _0: ptr\n  bb0:\n{}    return ()\n}}\n",
            drops.collect::<String>()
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
    fn a_promise_only_units_make_is_a_fault() {
        assert_eq!(faults(&one("readonly frozen", ""), &one("noalias", "")), 1);
        assert_eq!(faults(&one("frozen readonly", ""), &one("readonly", "")), 1);
        assert_eq!(faults(&one("readonly", ""), &one("readonly frozen", "")), 0);
    }

    #[test]
    fn a_variable_of_module_state_more_excuses_what_hangs_on_it_alone() {
        let (units, whole) = (state(1), state(2));
        let frozen = one("readonly frozen", "") + &units;
        assert_eq!(faults(&frozen, &(one("readonly", "") + &whole)), 0);
        assert_eq!(faults(&frozen, &(one("readonly", "") + &units)), 1);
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
    }
}
