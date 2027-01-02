//! Which way a program goes for how much of std it uses (`super`): what the unit saves is the check,
//! and for a build the lowering, of the functions of std the program reaches, and only a check of it
//! tells how many these are. A check leaves their number in the note for the next one ([`Used`]): a
//! whole one those whose bodies it looked at, one by the unit those it left to the unit. The two are
//! not the same: a whole one makes a function anew for the types it is called with, and one by the
//! unit goes through more of what a hook of the language might run. So each has its own limits, and a
//! check by the unit keeps what the last whole one looked at ([`Used::whole`]).
//!
//! Before the first, the program's load tells what it can ([`uses_much`]), and again after an edit
//! that brings the first regular expression or takes the last away: most of what these programs use
//! comes with it.

use std::collections::HashSet;

use velt_loader::{Loaded, OwnUses};
use velt_syntax::ast;

use super::Session;

/// How many functions of std a build looks at whole, and leaves to the unit, at least for the unit to
/// save more than reading it takes. By how many a whole one looks at alone, where one was made before
/// ([`Used::as_whole`]), so that no program goes to and fro. Builds after an edit by the clock (#7066): what
/// the unit costs more, in ms of 150 to 230, by the functions of a whole one (and those left to the unit):
/// 263: 12 (170), 278: 5 (193), 333: 1 (221), 341: 11 (269), 368: 9 (300) and -19 (219), 377: -15 (244),
/// 385: -8 (284), 403: -16 (289), 411: -16 (304), 460: -40 (308), 532: -26 (419). The second is for a program
/// that never was built whole: one it sends whole by mistake is by the unit from the next on, one it
/// sends to the unit stays.
const FEW_FOR_BUILD: (usize, usize) = (350, 240);

/// [`FEW_FOR_BUILD`], or `VELT_UNITS_FEW_FOR_BUILD` (`600:610`): for the tests of the ways a program goes
/// whose warm-up makes none of std's prebuilt objects. The runtime's functions count there too: hello
/// world looks at 505, and leaves the unit 584. A release compiler has no other limit.
fn few_for_build() -> (usize, usize) {
    if !cfg!(debug_assertions) {
        return FEW_FOR_BUILD;
    }
    let few = std::env::var("VELT_UNITS_FEW_FOR_BUILD").ok();
    let few = few.as_deref().and_then(|f| f.split_once(':'));
    few.and_then(|(whole, left)| Some((whole.parse().ok()?, left.parse().ok()?)))
        .unwrap_or(FEW_FOR_BUILD)
}

/// The same for a `velt check`, which knows of most of them what a program asks. By how many a whole one
/// looks at alone, where one was made before ([`Used::as_whole`]): how many it leaves to the unit tells
/// little of what it costs. Checks after an edit by the clock, whole and by the unit in ms, with what the
/// unit is left: of 0 functions 44 and 56, 67: 57 and 65 (67), 94: 59 and 67 (95), 99: 63 and 73 (80),
/// 103: 66 and 74 (84), 122: 68 and 73 (90), 123: 73 and 70 (92), 145: 73 and 68 (117), 176: 87 and 65
/// (59), 197: 154 and 73 (115), 235: 168 and 77 (153). The second is for a program that never was checked
/// whole: `Promise.all` leaves 52 and costs 20 ms more by the unit. One with a regular expression goes by
/// the unit whatever it uses: the smallest leaves 29, and by the clock takes 95 ms whole and 65 by the unit.
/// So does one with `Reflect` or `Proxy` ([`OwnUses::reflects`]): a whole check of `Reflect.has(a, "x")`
/// looks at 677, 245 ms and 133.
const FEW_FOR_CHECK: (usize, usize) = (130, 86);

/// How much of std a program used in its last check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Used {
    /// How many of its functions, as the way `by_unit` or whole counts them.
    pub(super) functions: usize,
    pub(super) by_unit: bool,
    /// It has the executor's own modules, not its hooks alone: one that waits for work on the blocking
    /// pool (`await readFile(…)`) or for a process. A whole build or check loads them all, 45,000 lines, though such a program uses few of their functions. Builds after an edit in
    /// millions of instructions, whole and by the unit: `readFile` 845 and 678, `writeFile` 777 and
    /// 622, `readDir` 832 and 658, where those of other programs with as many functions cost less
    /// whole (`readFileSync` 609 and 587, `existsSync` 476 and 535, hello world 264 and 457; #7066).
    pub(super) executor: bool,
    /// What [`uses_much`] and [`names_much`] said of it.
    pub(super) much: (bool, bool),
    /// Of one by the unit: how many functions the last whole one looked at, and how many the first by
    /// the unit after it left. What a whole one would look at now is about as many more or fewer as the
    /// unit is left ([`Used::as_whole`]). The two are of two checks with an edit between them: what that
    /// edit took away or brought, the program is counted too high or too low until it goes whole.
    pub(super) whole: Option<(usize, usize)>,
}

impl Used {
    /// As a note has it: `w` or `u`, a `+` or `-` for each of `much` and for `executor`, and the number.
    pub(super) fn text(&self) -> String {
        let sign = |yes| if yes { '+' } else { '-' };
        let way = if self.by_unit { 'u' } else { 'w' };
        let [uses, names, executor] = [self.much.0, self.much.1, self.executor].map(sign);
        let whole = (self.whole).map_or(String::new(), |(w, left)| format!(":{w}:{left}"));
        format!("{way}{uses}{names}{executor}{}{whole}", self.functions)
    }

    pub(super) fn parse(text: &str) -> Option<Used> {
        let (marks, number) = text.split_at_checked(4)?;
        let sign = |b: u8| match b {
            b'+' => Some(true),
            b'-' => Some(false),
            _ => None,
        };
        let &[way, uses, names, executor] = marks.as_bytes() else {
            return None;
        };
        let numbers = number.split(':').map(|n| n.parse().ok());
        let (functions, whole) = match numbers.collect::<Option<Vec<usize>>>()?[..] {
            [n] => (n, None),
            [n, w, left] => (n, Some((w, left))),
            _ => return None,
        };
        Some(Used {
            functions,
            whole,
            by_unit: match way {
                b'u' => true,
                b'w' => false,
                _ => return None,
            },
            executor: sign(executor)?,
            much: (sign(uses)?, sign(names)?),
        })
    }

    /// How many functions of std a whole build or check of the program would look at, as far as is known.
    fn as_whole(&self) -> Option<usize> {
        match (self.by_unit, self.whole) {
            (false, _) => Some(self.functions),
            (true, Some((whole, left))) => {
                Some(whole.saturating_add(self.functions).saturating_sub(left))
            }
            (true, None) => None,
        }
    }

    /// The same of the check after `last`, of a program that has as `much` in its text: with what the
    /// last whole one before it looked at.
    pub(super) fn after(self, last: Option<Used>) -> Used {
        let last = last.filter(|u| self.by_unit && u.much.0 == self.much.0);
        let whole = last.and_then(|u| match u.by_unit {
            true => u.whole,
            false => Some((u.functions, self.functions)),
        });
        Used { whole, ..self }
    }

    /// Why a build or a check alone of the program goes whole, if it does.
    pub(super) fn why_whole(&self, check_only: bool) -> Option<String> {
        let (whole, by_unit) = match check_only {
            true => FEW_FOR_CHECK,
            false => few_for_build(),
        };
        let (n, few) = match self.as_whole() {
            Some(n) => (n, whole),
            None => (self.functions, by_unit),
        };
        let much = check_only && self.much.0;
        (n < few && !self.executor && !much)
            .then(|| format!("its last check used {n} functions of std, fewer than {few}"))
    }
}

/// Has the check of `sess`, a whole one, loaded the executor's own modules ([`Used::executor`]), whose
/// code a debug build takes from the prebuilt object (velt_common `prebuilt::private`)?
pub(super) fn executor_loaded(sess: &Session) -> bool {
    use velt_common::std_hooks::prebuilt;
    let own = prebuilt::private(prebuilt::EXECUTOR);
    // By the name first: comparing each file's path with each module's was 5 % of hello world's build.
    let name = |m: &&'static str| m.rsplit('/').next().map(std::ffi::OsStr::new);
    let names: HashSet<&std::ffi::OsStr> = own.iter().filter_map(name).collect();
    let of_it = |f: &velt_common::SourceFile| {
        !f.is_unread()
            && f.path.file_stem().is_some_and(|n| names.contains(n))
            && own.iter().any(|m| f.path.with_extension("").ends_with(m))
    };
    (sess.std_files.iter()).any(|&f| of_it(sess.sm.get(f)))
}

/// Has the code of `loaded` outside std what brings many functions of std into every program that
/// has it: a regular expression, for a check `Reflect` or `Proxy`, or for a build, which takes in what a
/// check knows without looking, `JSON.parse` or `JSON.stringify`?
pub(super) fn uses_much(check_only: bool, loaded: &Loaded) -> bool {
    let uses = own_uses(loaded);
    let more = match check_only {
        true => uses.reflects,
        false => uses.json,
    };
    uses.regex || more
}

/// What the code of `loaded` outside std has, looked for once.
pub(super) fn own_uses(loaded: &Loaded) -> OwnUses {
    let own = loaded.modules.iter().filter(|m| !m.is_std);
    *(loaded.own.uses).get_or_init(|| uses_of(own.map(|m| &*m.ast)))
}

/// What `modules` have.
fn uses_of<'m>(modules: impl Iterator<Item = &'m ast::Module>) -> OwnUses {
    struct Find(OwnUses);
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn item(&mut self, item: &'a ast::Item) {
            if let ast::ItemKind::Class(c) = &item.kind {
                let own = c.methods.iter().filter(|m| m.is_getter && !m.is_static);
                self.0.message_getter |= own.map(|m| &m.decl).any(|d| d.sig.name.name == "message");
            }
        }
        fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
            self.0.tasks |= sig.is_async;
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Arrow { is_async, .. } => self.0.tasks |= is_async,
                // What the parser makes of `/ab+c/` too.
                ast::ExprKind::New { class, .. } => {
                    if let ast::TypeExprKind::Named { path, .. } = &class.kind {
                        let is = |name| matches!(path.as_slice(), [id] if id.name == name);
                        self.0.regex |= is("RegExp");
                        self.0.reflects |= is("Proxy");
                    }
                }
                ast::ExprKind::Member { object, prop, .. } => {
                    let of =
                        |name| matches!(&object.kind, ast::ExprKind::Ident(id) if id.name == name);
                    self.0.json |= of("JSON") && matches!(&*prop.name, "parse" | "stringify");
                    self.0.reflects |= of("Reflect") || of("Proxy");
                }
                _ => {}
            }
        }
    }
    let mut find = Find(OwnUses::default());
    modules.for_each(|m| velt_syntax::visit::walk_module(m, &mut find));
    find.0
}

/// [`uses_much`] by the `text` of the program's root file alone. A `/` where a value starts, and no
/// comment, is taken for a regular expression.
pub(super) fn names_much(check_only: bool, text: &str) -> bool {
    let json = || {
        ["JSON.parse", "JSON.stringify"]
            .iter()
            .any(|w| text.contains(w))
    };
    let reflects =
        || (["Reflect.", "new Proxy", "Proxy.revocable"].iter()).any(|w| text.contains(w));
    text.contains("new RegExp")
        || check_only && reflects()
        || !check_only && json()
        || has_regex(text.as_bytes())
}

/// Does the `text` of a program's root file look as if it printed a dynamic value and more after it
/// (`console.log(k, v)` with a `k: any`)? The value may be a format string, whose `%j` brings all of
/// JSON late in a whole check, which then starts over: 180 ms, and 76 by the unit. For the first check
/// alone: how much of std it used tells the next.
pub(super) fn prints_dynamic(text: &str) -> bool {
    // (A large program goes by its rounds.)
    let calls = text.match_indices("console.");
    text.len() <= super::LARGE_PROGRAM
        && calls
            .filter_map(|(at, _)| format_value(&text[at..]))
            .take(PRINTS_LOOKED_AT)
            .any(|first| {
                let end = first.find(|c: char| !is_name(c)).unwrap_or(first.len());
                first.contains(" as any") || declared_dynamic(text, &first[..end])
            })
}

/// Each of them is looked for in the whole text.
const PRINTS_LOOKED_AT: usize = 50;

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

/// Does `text` declare a variable or a parameter `name` of type `any` or `unknown`, or as what
/// `JSON.parse` gives?
fn declared_dynamic(text: &str, name: &str) -> bool {
    !name.is_empty()
        && text.match_indices(name).any(|(at, _)| {
            let after = text[at + name.len()..].trim_start();
            let of = |t: &str| {
                after.strip_prefix(t).is_some_and(|rest| {
                    let word = rest.trim_start().split(|c| !is_name(c)).next();
                    matches!(word, Some("any" | "unknown"))
                })
            };
            let parsed = || {
                let value = after.strip_prefix('=').map(str::trim_start);
                value.is_some_and(|v| v.starts_with("JSON.parse("))
            };
            !text[..at].ends_with(is_name) && (of(":") || parsed())
        })
}

/// The first argument of the call that `text`, from a `console.` on, starts with, where it is no
/// literal and another follows it.
fn format_value(text: &str) -> Option<&str> {
    let (name, args) = text["console.".len()..].split_once('(')?;
    let args = args.trim_start();
    let value = args.starts_with(|c| is_name(c) && !char::is_numeric(c) || c == '(');
    if !value || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let (mut depth, mut quote) = (0, None);
    for (at, c) in args.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')') if depth == 0 => return None,
            (None, ')' | ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => return Some(&args[..at]),
            _ => {}
        }
    }
    None
}

/// Does the `text` have what takes the build of a small program over [`FEW_FOR_BUILD`]? One of functions,
/// classes and strings looks at some 150 functions of std whole, arrays and texts with a value in them bring
/// it to 300, and each of these beyond: a `Map` (350 to 420), tasks, JSON, a value of any type (830).
pub(super) fn names_some(text: &str) -> bool {
    const SOME: [&str; 13] = [
        "new Map",
        "new Set",
        "Map<",
        "Set<",
        ": any",
        "as any",
        "<any",
        ": unknown",
        "as unknown",
        "async ",
        "await ",
        "Promise",
        "JSON",
    ];
    SOME.iter().any(|word| text.contains(word))
}

fn has_regex(text: &[u8]) -> bool {
    text.iter().enumerate().any(|(i, &b)| {
        let starts = || {
            let before = text[..i].trim_ascii_end();
            (before.last()).is_none_or(|b| b"(,=:[!&|?{};>".contains(b))
                || before.ends_with(b"return")
        };
        b == b'/' && text.get(i + 1).is_some_and(|n| !b"/*> \n".contains(n)) && starts()
    })
}

#[cfg(test)]
#[path = "bodies_tests.rs"]
mod tests;
