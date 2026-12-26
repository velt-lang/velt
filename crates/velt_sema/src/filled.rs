//! Facts of the whole program that a pass between collection and bodies fills ([`Filled`]): what a
//! decorator says, the defaults of an interface's methods, …. One read before its pass looks like a
//! "no": an empty table has no entry, and nothing says that the answer comes later. A program was
//! compiled wrong for it three times (#7066), each found by chance.
//!
//! A pass runs in parts: for std, for the app, for a batch of std's modules added while bodies are
//! checked. So a collection says from which definition on it adds some ([`Filled::expect`]), and the
//! pass when it is done with them ([`Filled::settle`]). A read names the definition it is about
//! ([`Filled::of`]): in a compiler with debug assertions, one of a definition that still waits stops
//! with an ICE that names the field and the pass. In a release compiler a `Filled<T>` is its `T`.

use crate::hir::DefId;

/// A `T` that a pass fills for the definitions collected (module docs).
#[derive(Clone, Debug, Default)]
pub(crate) struct Filled<T> {
    value: T,
    #[cfg(debug_assertions)]
    wait: Wait,
}

/// Which definitions the pass has yet to fill.
#[cfg(debug_assertions)]
#[derive(Clone, Debug, Default)]
struct Wait {
    /// The field of `Ctx`, and the pass that fills it (`units::codec::unit`'s list).
    names: (&'static str, &'static str),
    /// Where each collection the pass has not run for starts, one inside the other.
    from: Vec<u32>,
    /// What it has run for beyond the first of them: a batch added while an outer one waits
    /// (`body::added_bodies`), or what a body checked while signatures are collected needs.
    done: Vec<(u32, u32)>,
    /// Those of `done` it left for its turn.
    left: rustc_hash::FxHashSet<u32>,
}

#[cfg_attr(not(debug_assertions), allow(unused_variables))]
impl<T> Filled<T> {
    /// A collection adds the definitions from `from` on: they wait for the pass (`names`: the field
    /// and its pass).
    pub(crate) fn expect(&mut self, from: u32, names: (&'static str, &'static str)) {
        #[cfg(debug_assertions)]
        {
            self.wait.names = names;
            self.wait.from.push(from);
        }
    }

    /// The pass is done with the definitions from `from` to `end`.
    pub(crate) fn settle(&mut self, from: u32, end: u32) {
        #[cfg(debug_assertions)]
        {
            let w = &mut self.wait;
            w.from.retain(|&f| f < from);
            match w.from.is_empty() {
                true => {
                    w.done.clear();
                    w.left.clear();
                }
                false => {
                    w.left.retain(|d| !(from..end).contains(d));
                    w.done.push((from, end));
                }
            }
        }
    }

    /// The pass has filled the definitions from `from` to `end` ahead of its turn, for a body checked
    /// while signatures are collected, but for `left`.
    pub(crate) fn settle_early(&mut self, from: u32, end: u32, left: Vec<DefId>) {
        #[cfg(debug_assertions)]
        {
            self.wait.done.push((from, end));
            self.wait.left.extend(left.iter().map(|d| d.0));
        }
    }

    /// The value, read for what it says of `d`, which the pass must have filled.
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn of(&self, d: DefId) -> &T {
        #[cfg(debug_assertions)]
        if self.waits(d) {
            let (field, pass) = self.wait.names;
            panic!(
                "ICE: `{field}` of definition {} read before {pass} has filled it",
                d.0
            );
        }
        &self.value
    }

    /// The value for the pass itself.
    pub(crate) fn fill(&mut self) -> &mut T {
        &mut self.value
    }

    /// The value as far as it is filled, for the pass's own steps, which read what they just wrote.
    pub(crate) fn filling(&self) -> &T {
        &self.value
    }

    /// The value where no one definition is asked about: every one must be filled.
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn all(&self) -> &T {
        #[cfg(debug_assertions)]
        if !self.wait.from.is_empty() {
            let (field, pass) = self.wait.names;
            panic!("ICE: `{field}` read before {pass} has filled it");
        }
        &self.value
    }

    #[cfg(debug_assertions)]
    fn waits(&self, d: DefId) -> bool {
        let w = &self.wait;
        w.from.iter().any(|&f| d.0 >= f)
            && (w.left.contains(&d.0) || !w.done.iter().any(|&(a, b)| (a..b).contains(&d.0)))
    }
}

/// In a unit test, does the program checked have the pass of `field` left out, as one that comes
/// too late is: does it declare an interface `late_<field>`? The tests below show that a read then stops.
pub(crate) fn left_out(cx: &crate::ctx::Ctx, field: &str) -> bool {
    cfg!(test)
        && (cx.scopes.get(cx.root)).is_some_and(|s| s.items.contains_key(&format!("late_{field}")))
}

/// A unit is saved once its passes are done: what a loaded one brings is filled.
impl<T: crate::units::codec::Codec + Default> crate::units::codec::Codec for Filled<T> {
    fn enc(&self, w: &mut crate::units::codec::Writer) {
        self.all().enc(w);
    }

    fn dec(r: &mut crate::units::codec::Reader) -> Self {
        Filled {
            value: T::dec(r),
            ..Filled::default()
        }
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    const NAMES: (&str, &str) = ("decorator_uses", "decorators::check");

    fn stops(f: &Filled<u8>, d: u32) -> Option<String> {
        let read = std::panic::AssertUnwindSafe(|| *f.of(DefId(d)));
        let stopped = std::panic::catch_unwind(read).err()?;
        Some(
            stopped
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default(),
        )
    }

    #[test]
    fn a_read_before_the_pass_names_the_field_the_definition_and_the_pass() {
        let mut f = Filled::<u8>::default();
        f.expect(0, NAMES);
        f.settle(0, 640);
        f.expect(640, NAMES);
        assert_eq!(stops(&f, 639), None);
        assert_eq!(
            stops(&f, 812).as_deref(),
            Some("ICE: `decorator_uses` of definition 812 read before decorators::check has filled it")
        );
        f.settle(640, 900);
        assert_eq!(stops(&f, 812), None);
    }

    #[test]
    fn a_batch_added_while_the_rest_waits_is_filled_alone() {
        let mut f = Filled::<u8>::default();
        f.expect(100, NAMES);
        f.expect(200, NAMES);
        f.settle(200, 250);
        assert_eq!(stops(&f, 220), None);
        assert!(stops(&f, 150).is_some());
        assert!(stops(&f, 260).is_some());
        f.settle(100, 300);
        assert_eq!(stops(&f, 150), None);
    }

    #[test]
    fn what_is_filled_early_is_read_while_the_rest_waits() {
        let mut f = Filled::<u8>::default();
        f.expect(10, NAMES);
        f.settle_early(10, 20, vec![DefId(12)]);
        assert_eq!(stops(&f, 11), None);
        assert!(stops(&f, 12).is_some());
        assert!(stops(&f, 20).is_some());
        f.settle(10, 30);
        assert_eq!(stops(&f, 12), None);
    }

    #[test]
    fn a_definition_made_after_the_pass_waits_for_nothing() {
        let mut f = Filled::<u8>::default();
        f.expect(0, NAMES);
        f.settle(0, 640);
        assert_eq!(stops(&f, 5000), None);
        f.expect(6000, NAMES);
        let all = std::panic::AssertUnwindSafe(|| *f.all());
        assert!(std::panic::catch_unwind(all).is_err());
    }

    /// Checks `program` with the pass of `field` left out, whole and by units, and expects each to
    /// stop at a read of it; and, with the pass, that it is accepted.
    fn stops_without(field: &str, pass: &str, program: &str) {
        use crate::script_locals::sema_tests::programs;
        use crate::units::codec::{defs_tests::check_by_units, hook::Hook};
        let hook = || Hook {
            inspect: None,
            program_facts: false,
        };
        let whole = |src: &str| {
            let loaded = programs::load_src(src);
            crate::check_with(&loaded.modules, loaded.root, crate::CheckOptions::default())
        };
        let by_units = |src: &str| check_by_units(src, hook());
        let ways: [(&str, &dyn Fn(&str) -> _); 2] = [("whole", &whole), ("by units", &by_units)];
        for (how, check) in ways {
            let (checked, diags) = check(program);
            assert!(checked.is_some(), "{how}: {diags:?}");
            let late = format!("interface late_{field} {{ n: number }}\n{program}");
            let run = std::panic::AssertUnwindSafe(|| check(&late).0.is_some());
            let said = match std::panic::catch_unwind(run) {
                Ok(accepted) => panic!("{how}: no read of `{field}` stopped ({accepted})"),
                Err(p) => p.downcast_ref::<String>().cloned().unwrap_or_default(),
            };
            let (start, end) = (
                format!("ICE: `{field}`"),
                format!("before {pass} has filled it"),
            );
            assert!(
                said.starts_with(&start) && said.ends_with(&end),
                "{how}: {said}"
            );
        }
    }

    #[test]
    fn a_call_reads_what_decorators_say_of_the_function() {
        let program = "function f(): number { return 1; }\nconsole.log(f());\n";
        stops_without("decorator_uses", "decorators::check", program);
    }

    #[test]
    fn a_call_through_an_interface_reads_its_defaults() {
        let program = "interface Shape { size(by?: number): number }
const one: Shape = { size: (by?: number) => by ?? 1 };
console.log(one.size());
";
        stops_without("iface_defaults", "body::iface_defaults", program);
    }

    #[test]
    fn a_virtual_call_reads_the_entries_that_fill_defaults() {
        let program = "class A { m(by: number = 1): number { return by; } }
class B extends A { override m(by: number = 2): number { return by; } }
function call(a: A): number { return a.m(); }
console.log(call(new B()), call(new A()));
";
        stops_without(
            "fill_bodies",
            "virtual_defaults::build_fill_bodies",
            program,
        );
    }

    #[test]
    fn a_property_of_the_global_object_reads_its_variable() {
        let program = "Object.defineProperty(globalThis, \"seen\", { value: 1, writable: true });
console.log((globalThis as { seen?: number }).seen);
";
        stops_without("global_slots", "global_this::declare", program);
    }

    #[test]
    fn a_read_of_a_field_without_a_type_reads_the_one_inferred() {
        let program = "function one(): number { return 1; }
class A { n = one(); }
console.log(new A().n);
";
        stops_without("inferred_fields", "field_inference::infer", program);
    }
}
