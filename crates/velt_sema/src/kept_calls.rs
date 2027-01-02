//! The checks that go down the calls of generic code (`crate::record_keys`, `crate::struct_tuples`,
//! `crate::undefined_args`), left out of a kept check's reload (`crate::kept`) where the program says the same
//! calls and types as in the kept check (`crate::facts::Calls`).
//!
//! They only report, and a kept check has nothing to report. They read the bodies' calls and types, the types
//! of the program, its implementations, what functions throw, and two lists of type parameters a struct can't
//! stand for: all of it is compared ([`Around`]). What they leave behind is the types they make on their
//! way, which are made again in the same order, so that later ones have the numbers they had.

use std::cell::RefCell;
use std::rc::Rc;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::facts::Calls;
use crate::hir::{DefId, TyId, TyKind};
use crate::inst_sites::Uses;
use crate::kept_checks::surroundings;
use crate::kept_rules::{checks, differs, Asked, Rules};
use crate::units::codec::content_of;

thread_local! {
    /// Why this thread's last check ran them over the whole program; `None`: it didn't.
    static LEFT: RefCell<Option<&'static str>> = const { RefCell::new(Some(NONE_KEPT)) };
}

const NONE_KEPT: &str = "no answers are kept";

/// Why this thread's last check ran these checks over the whole program, once: `None`, it didn't.
pub(crate) fn left() -> Option<&'static str> {
    LEFT.replace(Some(NONE_KEPT))
}

/// What the kept check has of them.
pub(crate) struct Kept {
    calls: Calls,
    around: Around,
    /// The types made by those before the JSON check, and by those after.
    made: [Vec<TyKind>; 2],
}

impl Kept {
    /// The names it knows, for the facts taken later.
    pub(crate) fn known(&self) -> crate::facts::Known {
        crate::facts::Known::over(self.calls.known.clone())
    }
}

/// What these checks read beside the bodies' calls and types.
pub(crate) struct Around {
    defs: usize,
    /// The types from the first the passes made on, the implementations, the functions used as values.
    of_program: [u64; 3],
    /// What each function throws, which a type may hold.
    throws: u64,
    /// The program writes `undefined` somewhere.
    undefined: bool,
    /// Generic code writes a field of a type parameter's value, or makes a proxy of one.
    params: bool,
    /// The program reads members by name: every method of a value converted to `any` may run then.
    /// (An edit that turns it on brings live std code too, or an object type, and is refused before; it is
    /// asked all the same, as these checks read it.)
    by_name: bool,
}

impl Around {
    fn of(cx: &Ctx, types: usize) -> Around {
        let throws: Vec<Option<TyId>> = (cx.unit_fns().into_iter())
            .map(|d| match &cx.info[d.0 as usize] {
                DefInfo::Fn(f) => f.throws,
                _ => None,
            })
            .collect();
        Around {
            defs: cx.defs.len(),
            of_program: surroundings(cx, types),
            throws: content_of(&throws),
            undefined: cx.writes_undefined,
            params: !cx.param_field_writes.is_empty() || !cx.param_proxy_targets.is_empty(),
            by_name: crate::glue_reach::members_by_name(cx),
        }
    }

    /// What is another in `now`.
    fn other(&self, now: &Around) -> Option<&'static str> {
        let Around {
            defs,
            of_program,
            throws,
            undefined,
            params,
            by_name,
        } = self;
        [
            (*defs != now.defs, "other definitions"),
            (
                *of_program != now.of_program,
                "other types, implementations or function values",
            ),
            (*throws != now.throws, "what a function throws"),
            (*undefined != now.undefined, "the first `undefined`"),
            (
                *params != now.params,
                "a type parameter that can't be a struct",
            ),
            (*by_name != now.by_name, "the first member read by name"),
        ]
        .into_iter()
        .find_map(|(other, what)| other.then_some(what))
    }
}

/// How these checks run in the check at hand.
pub(crate) enum Way<'m> {
    /// Over the whole program.
    Whole,
    /// So too, and what they find is kept.
    Keep {
        rules: Rc<Rules<'m>>,
        around: Around,
        calls: Option<Calls>,
        reported: usize,
        made: Vec<TyKind>,
    },
    /// Not at all. The other context runs them, where the two are compared.
    Left {
        rules: Rc<Rules<'m>>,
        twin: Option<Box<Ctx<'m>>>,
    },
}

impl<'m> Way<'m> {
    pub(crate) fn of(cx: &mut Ctx<'m>) -> Way<'m> {
        match &cx.rules {
            Asked::On(rules, types) => Way::Keep {
                around: Around::of(cx, *types),
                rules: rules.clone(),
                calls: None,
                reported: cx.diags.len(),
                made: vec![],
            },
            Asked::ByToo(rules, _, asked) => {
                let (rules, asked) = (rules.clone(), asked.clone());
                let why =
                    crate::timings::pass("kept: calls and types", || refused(cx, &rules, &asked));
                LEFT.set(why);
                cx.for_reload.same_calls = why.is_none();
                match why {
                    Some(why) => {
                        crate::timings::say(|| format!("the calls over the whole program: {why}"));
                        Way::Whole
                    }
                    None => Way::Left {
                        twin: checks().then(|| Box::new(cx.clone())),
                        rules,
                    },
                }
            }
            _ => Way::Whole,
        }
    }

    /// The checks before the JSON types', `run`: the instantiation sites they found, if they ran.
    pub(crate) fn first(
        &mut self,
        cx: &mut Ctx<'m>,
        run: impl Fn(&mut Ctx<'m>) -> Vec<(DefId, Uses)>,
    ) -> Option<Vec<(DefId, Uses)>> {
        let from = cx.ty.table.len();
        match self {
            Way::Whole => Some(run(cx)),
            Way::Keep { calls, made, .. } => {
                let uses = run(cx);
                *made = made_from(cx, from);
                let of = crate::timings::pass("kept: calls and types", || Calls::of(cx, &uses));
                *calls = Some(of);
                Some(uses)
            }
            Way::Left { rules, twin } => {
                make(cx, 0, rules);
                if let Some(twin) = twin {
                    // The order they are made in goes by which function says a type first.
                    // (So a type kept though nobody says it any more isn't seen here: the comparison of
                    // calls and types refuses that edit.)
                    make(twin, 0, rules);
                    run(twin);
                    crate::json::check_json_types(twin);
                }
                None
            }
        }
    }

    /// The checks after the JSON types', `run`, of those sites.
    pub(crate) fn second(
        self,
        cx: &mut Ctx<'m>,
        uses: Option<&[(DefId, Uses)]>,
        run: impl Fn(&mut Ctx<'m>, &[(DefId, Uses)]),
    ) {
        let from = cx.ty.table.len();
        match self {
            Way::Whole => run(cx, uses.unwrap_or_default()),
            Way::Keep {
                rules,
                around,
                calls,
                reported,
                made,
            } => {
                run(cx, uses.unwrap_or_default());
                let clean = cx.diags.len() == reported && !around.params;
                if let (Some(calls), true) = (calls, clean) {
                    rules.keep_calls(Kept {
                        calls,
                        around,
                        made: [made, made_from(cx, from)],
                    });
                }
            }
            Way::Left { rules, twin } => {
                make(cx, 1, &rules);
                if let Some(mut twin) = twin {
                    make(&mut twin, 1, &rules);
                    let uses = crate::inst_sites::collect(&mut twin, false);
                    run(&mut twin, &uses);
                    if let Some(what) = differs(cx, &twin) {
                        panic!("ICE: the checks of calls and types left out gave another program: {what}");
                    }
                }
            }
        }
    }
}

/// Why they run over the whole program, where the functions `asked` may be others than in the kept check.
fn refused<'m>(cx: &mut Ctx<'m>, rules: &Rules<'m>, asked: &[DefId]) -> Option<&'static str> {
    let Some(kept) = rules.calls_kept() else {
        return Some(NONE_KEPT);
    };
    if crate::error_count(cx) > 0 {
        return Some("something is reported");
    }
    let is_fn = |d: &DefId| matches!(&cx.info[d.0 as usize], DefInfo::Fn(_));
    if !asked.iter().all(is_fn) {
        return Some("other than functions");
    }
    let now = Around::of(cx, rules.types());
    let other = kept.around.other(&now);
    other.or_else(|| kept.calls.news(cx, asked, |d| rules.body(d).clone()))
}

/// The types made since there were `from`.
pub(crate) fn made_from(cx: &Ctx, from: usize) -> Vec<TyKind> {
    (from..cx.ty.table.len())
        .map(|t| cx.ty.table.kind(TyId(t as u32)).clone())
        .collect()
}

/// The types they made in the kept check, before (0) or after (1) the JSON types' check.
fn make(cx: &mut Ctx, part: usize, rules: &Rules) {
    make_again(cx, rules.calls_kept().map_or(&[][..], |k| &k.made[part]));
}

/// Makes the types `made` in the kept check, none of which is there, in the same order.
pub(crate) fn make_again(cx: &mut Ctx, made: &[TyKind]) {
    for kind in made {
        let at = cx.ty.table.len();
        let t = cx.ty.intern(kind.clone());
        debug_assert_eq!(
            t.0 as usize, at,
            "ICE: a type a kept check's pass made was there"
        );
    }
}
