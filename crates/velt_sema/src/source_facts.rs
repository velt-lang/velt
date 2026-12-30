//! What the check of the bodies asks of the program's own source at its first calls, member reads and
//! arguments, whatever they are: every one of these questions is about each function and class of the
//! program, so one walk over it answers them all. Each asker keeps its answer as it needs it.
//!
//! An answer is read off the syntax trees alone. The walk is of the modules there are when it runs: a
//! question first asked after another module came (generated code) takes a walk of its own.

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::visit::{walk_module, Both};

use crate::body::expr::own_facts::Finds;
use crate::called_params::Functions;
use crate::ctx::Ctx;
use crate::read_first::Places;
use crate::throws::{Wrapped, WrapperSource};

/// The answers of one walk.
#[derive(Clone)]
pub(crate) struct SourceFacts {
    /// How many modules there were.
    modules: usize,
    /// The bits of `FnCx::program_facts` that one walk tells.
    pub(crate) bits: u16,
    /// `Ctx::wrapped_params`.
    pub(crate) wrapped: Rc<Wrapped>,
    /// `Ctx::only_called`.
    pub(crate) only_called: Rc<FxHashSet<Span>>,
    /// `Ctx::own_places`, once asked for, and of how many modules that aren't std's: a module of std
    /// that comes later changes nothing in it.
    places: Option<(usize, Rc<Places>)>,
}

impl Ctx<'_> {
    /// The answers for the modules there are now.
    pub(crate) fn source_facts(&mut self) -> SourceFacts {
        let modules = self.modules.len();
        if let Some(f) = self.source_facts.as_ref().filter(|f| f.modules == modules) {
            return f.clone();
        }
        let mut found = Both(
            Finds::default(),
            Both(WrapperSource::default(), Functions::default()),
        );
        for m in self.modules.iter().filter(|m| !m.is_std) {
            walk_module(&m.ast, &mut found);
        }
        let Both(finds, Both(wrappers, called)) = found;
        let std = self.modules.iter().filter(|m| m.is_std).map(|m| m.file);
        let facts = SourceFacts {
            modules,
            bits: finds.bits(),
            wrapped: Rc::new(Wrapped::of(wrappers, std.collect())),
            only_called: Rc::new(called.only_called()),
            places: self.source_facts.take().and_then(|f| f.places),
        };
        self.source_facts = Some(facts.clone());
        facts
    }

    /// Where the program's own code writes members, for `crate::read_first`: few programs ask.
    pub(crate) fn own_places(&mut self) -> Rc<Places> {
        let own = self.modules.iter().filter(|m| !m.is_std).count();
        let known = self.source_facts.as_ref().and_then(|f| f.places.clone());
        if let Some((_, places)) = known.filter(|(of, _)| *of == own) {
            return places;
        }
        let places = Rc::new(Places::of(self));
        if self.source_facts.is_none() {
            self.source_facts();
        }
        if let Some(facts) = &mut self.source_facts {
            facts.places = Some((own, places.clone()));
        }
        places
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceModule;
    use velt_common::FileId;

    fn module(file: u32, path: &str, src: &str) -> SourceModule {
        let (ast, errors) = velt_syntax::parse_file(FileId(file), src);
        assert!(errors.is_empty(), "{errors:?}");
        SourceModule {
            path: path.into(),
            is_std: false,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file: FileId(file),
            ast: ast.into(),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        }
    }

    /// The walk answers each question for itself.
    #[test]
    fn each_question_is_answered_on_its_own() {
        use crate::body::expr::proxy_field_errors::{
            GETTER_ONLY, GETTER_THROWS, OWN_GETTER_THROWS, OWN_JSON_THROWS, RECEIVERS,
        };
        let plain = "function plain(n: number): number { return n; }\n";
        let ask = |text: &str| {
            let modules = [module(0, "main", &format!("{plain}{text}"))];
            let mut cx = Ctx::new(&modules, 0);
            let f = cx.source_facts();
            (f.bits, f.only_called.len(), f.wrapped.marked())
        };
        assert_eq!(ask(""), (0, 0, 0));
        for (text, bits) in [
            ("class A { get a(): number { return 1; } }", GETTER_ONLY),
            (
                "class A { get a(): number { throw 1; } set a(n: number) { console.log(n); } }",
                GETTER_THROWS,
            ),
            (
                "const o = { get a() { throw 1; }, set a(n: number) { console.log(n); } };",
                GETTER_THROWS | OWN_GETTER_THROWS,
            ),
            ("const o = { toJSON() { throw 1; } };", OWN_JSON_THROWS),
            ("Reflect.get({}, \"a\", {});", RECEIVERS),
        ] {
            assert_eq!(ask(text), (bits, 0, 0), "{text}");
        }
        let called = "function twice(f: () => number): number { return f() + f(); }";
        assert_eq!(ask(called), (0, 1, 0));
        let wraps = "function kept<T>(v: T): T { return v as any as T; }";
        assert_eq!(ask(wraps), (0, 0, 1));
    }

    /// A module generated in the middle of the check has functions too: what the walk before it found
    /// is no answer about them.
    #[test]
    fn a_module_that_came_since_is_walked_too() {
        let first = [module(
            0,
            "main",
            "function pick(f: (a: number) => number, n: number): number { return f(n + n); }",
        )];
        let later = module(
            1,
            "made",
            "function twice(g: () => number): number { return g() + g(); }\n\
             class Reads { get only(): number { return 1; } }\n\
             function kept<T>(v: T): T { return v as any as T; }",
        );
        let mut cx = Ctx::new(&first, 0);
        let before = cx.source_facts();
        assert_eq!((before.only_called.len(), before.bits), (1, 0));
        assert!(
            Rc::ptr_eq(&before.wrapped, &cx.source_facts().wrapped),
            "walked again"
        );
        cx.modules.push(&later);
        let after = cx.source_facts();
        assert_eq!(after.only_called.len(), 2);
        assert_ne!(after.bits, 0, "the getter without a setter");
        assert!(!Rc::ptr_eq(&before.wrapped, &after.wrapped));
    }
}
