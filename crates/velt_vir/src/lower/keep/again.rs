//! Asking again (#5249): the question a function asked in an earlier build, in this program. A
//! version of a function kept from that build stands for it where every answer is the same.
//!
//! A question is what record.rs noted: what was asked, by name, and about what. The table here
//! has them all; one it doesn't have, or about something this program hasn't, has no answer, and
//! the function is lowered. The program's answers are not noted for anyone here.

use velt_common::std_hooks::{Hook, HOOKS};
use velt_sema::hir::{DefId, TyId};

use super::unsay::Unsay;
use crate::lower::program::Numbered;
use crate::lower::quiet::Quiet;
use crate::lower::record::{stored_def, Said, Say};
use crate::lower::scope_stores::say_scopes;
use crate::lower::{Cx, FnLower};

/// The table: `name: |arguments| answer`, where `cx` is the program and `lw` a function of it that
/// has no code.
macro_rules! questions {
    ($cx:ident, $what:ident, $of:ident;
     $($name:ident: |$($arg:pat_param),*| $($ty:ty),* => $answer:expr;)*) => {
        match $what {
            $(stringify!($name) => {
                #[allow(unused_parens)]
                let ($($arg),*) = <($($ty),*) as Unsay>::unsay($of)?;
                Some($answer.say())
            })*
            _ => None,
        }
    };
}

/// Questions whose answer the pass may still change: asked again each time.
pub(super) const CHANGING: [&str; 4] =
    ["by_ref_param", "closure_parent", "rest_closure", "sketches"];

/// Those about a function and all it calls, whose answers are found together (cyclic.rs).
const CIRCLES: [&str; 4] = ["quiet", "returns_lazy", "returns_plain", "tracks_caller"];

/// How the questions of one pass did when asked again, for the test of the table
/// (`VELT_ASKED_AGAIN`).
#[derive(Default)]
pub(in crate::lower) struct Again {
    /// Per question kind: asked, without an answer, with another one.
    kinds: rustc_hash::FxHashMap<&'static str, [usize; 3]>,
    /// Some of those with another answer.
    pub wrong: Vec<String>,
}

impl std::fmt::Display for Again {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kinds: Vec<_> = self.kinds.iter().collect();
        kinds.sort();
        for (what, [all, none, wrong]) in kinds {
            writeln!(f, "again {what} {all} {none} {wrong}")?;
        }
        self.wrong
            .iter()
            .try_for_each(|w| writeln!(f, "again-wrong {w}"))
    }
}

impl<'h> Cx<'h> {
    /// Asks every question of `asked` again, without the answers there are about functions that call
    /// each other: whoever was asked first gave one that the others went by. Those of [`CIRCLES`]
    /// are asked with none before them; then all in the other order, each after the ones before it.
    pub(in crate::lower) fn check_again(
        &mut self,
        asked: &rustc_hash::FxHashMap<crate::lower::FuncId, crate::lower::record::Asked>,
    ) -> Again {
        let mut out = Again::default();
        let mut seen = rustc_hash::FxHashSet::default();
        let all = asked.values().filter(|a| a.own.is_none());
        let mut all: Vec<_> = (all.flat_map(|a| a.questions.iter()))
            .filter(|(what, of, is)| seen.insert((*what, of, is)))
            .collect();
        all.sort_by_cached_key(|(what, of, _)| {
            let mut text = what.to_string();
            self.spell_said(of, &mut text);
            text
        });
        let back = all.iter().rev().map(|q| (*q, 0));
        let all: Vec<_> = all.iter().map(|q| (*q, 1)).chain(back).collect();
        self.forget_circles();
        for (i, ((what, of, is), counts)) in all.iter().enumerate() {
            if i * 2 == all.len() || i * 2 < all.len() && CIRCLES.contains(what) {
                self.forget_circles();
            }
            let mut now = self.ask_again(what, of);
            if now.as_ref().is_some_and(|now| now != is) {
                // One of a function lowered again in the pass (late_answers.rs).
                let mut late = std::mem::take(&mut self.late.answers);
                for then in &mut late {
                    if now.as_ref() != Some(is) {
                        std::mem::swap(&mut self.boxing, then);
                        now = self.ask_again(what, of);
                        std::mem::swap(&mut self.boxing, then);
                    }
                }
                self.late.answers = late;
            }
            let n = out.kinds.entry(what).or_default();
            n[0] += counts;
            match now {
                Some(now) if now == *is || CHANGING.contains(what) => {}
                Some(now) => {
                    n[2] += 1;
                    if n[2] <= 5 {
                        let mut text = format!("{what} ");
                        self.spell_said(of, &mut text);
                        text.push_str(": ");
                        self.spell_said(is, &mut text);
                        text.push_str(" now ");
                        self.spell_said(&now, &mut text);
                        out.wrong.push(text);
                    }
                }
                None => n[1] += counts,
            }
        }
        out
    }

    /// The answers about functions that may call each other are worked out anew.
    fn forget_circles(&mut self) {
        self.quiet = Default::default();
        self.untracked = Default::default();
        self.started_returns = Default::default();
        self.lazy_hands = Default::default();
        self.plain_returns = Default::default();
        self.dispose_types.clear();
    }

    /// The answer to `what` about `of` in this program.
    pub(in crate::lower) fn ask_again(&mut self, what: &str, of: &Said) -> Option<Said> {
        match (what, of) {
            ("def", Said::Def(d)) => return Some(Said::Content(*d)),
            // That it is here is the answer.
            ("imp", _) => return Some(().say()),
            ("dyn_members_known", _) => return Some(self.hir.dyn_members().is_some().say()),
            ("module_state", _) => return Some(self.hir.module_state().is_some().say()),
            ("hooks_demanded", _) => {
                return Some(self.hir.hooks_demanded().contains(usize::unsay(of)?).say())
            }
            ("impls_of", Said::Def(d)) => {
                let all = self.impls_of(*d);
                return Some(Said::List(all.iter().map(|&i| Said::Imp(i)).collect()));
            }
            ("scope_stores", _) => {
                let (def, targs) = <(DefId, Vec<TyId>)>::unsay(of)?;
                return Some(say_scopes(&self.scopes_of(def, &targs)));
            }
            ("hook", _) => return Some(self.hook_declared(hook_named(of)?).say()),
            ("ffi_hook", _) => {
                return Some(self.prelude_def(&String::unsay(of)?)?.say());
            }
            ("static_atomic", Said::Def(d)) => {
                let stored = self.lw().is_static_atomic(*d);
                return Some(stored_def(*d, stored));
            }
            ("table_data", Said::Def(d)) => {
                let stored = self.lw().has_table_data(*d);
                return Some(stored_def(*d, stored));
            }
            ("number", _) => {
                let (kind, id) = match of {
                    Said::Ty(t) => (Numbered::Type, t.0),
                    Said::Def(d) => (Numbered::Def, d.0),
                    _ => return None,
                };
                return Some(self.number_of(kind, id).say());
            }
            ("path_shown", Said::At(at)) => {
                return Some(self.path_shown(at.file)?.say());
            }
            ("entry", Said::Def(d)) => return Some(self.hir.is_entry(*d).say()),
            _ => {}
        }
        if let Some(a) = self.boxing.ask_field(what, of) {
            return Some(a);
        }
        if let Some(a) = self.hir.ask_table(what, of) {
            return Some(a);
        }
        self.ask_method(what, of)
    }

    fn ask_method(&mut self, what: &str, of: &Said) -> Option<Said> {
        let cx = self;
        questions! { cx, what, of;
            absent_class: |d| DefId => cx.absent_class(d);
            adopt: |p| TyId => cx.adopt_agg(p);
            all_state: |t| TyId => cx.all_state_agg(t);
            body_throws: |d| DefId => cx.body_throws(d);
            calls_members: |()| () => cx.calls_members();
            class_built: |t| TyId => cx.class_built(None, t);
            class_loaded: |n| String => cx.class_loaded(&n);
            class_named: |n| String => cx.class_named(&n);
            collection_method_throws: |t| TyId => cx.collection_method_throws(t);
            class_order: |d| DefId => cx.class_order(d);
            fn_named: |n| String => cx.fn_named(&n);
            generated_code: |d| DefId => cx.generated_code(d);
            held_types: |()| () => cx.held_types(None);
            hierarchy: |t| TyId => cx.hierarchy_classes(None, t);
            holds_values: |t| TyId => cx.holds_values(t);
            iface_slots: |()| () => cx.iface_slots();
            implements: |t| TyId => cx.implements(t);
            method_named: |n| String => cx.method_named(&n);
            nothing_carrier: |()| () => cx.nothing_carrier();
            proxy_traced_as: |t| TyId => cx.proxy_traced_as(None, t);
            this_use: |d| DefId => cx.this_use(d);
            undefined_arrays: |()| () => cx.undefined_arrays();
            undefined_union: |t| TyId => cx.may_be_undefined_union(t);
            unset_array: |t| TyId => cx.may_be_undefined_array(t);
            upcast_base: |d| DefId => cx.upcast_base(d);
            user_throws: |()| () => cx.lw().user_throws();
            view_sources: |t| TyId => cx.lw().view_sources(t);
            viewed_as: |t| TyId => cx.lw().viewed_as(t);
            views_arrays: |t| TyId => cx.views_arrays(t);
            bound_holds: |i, ts, t| DefId, Vec<TyId>, TyId => cx.bound_holds(i, ts, t);
            by_ref_param: |d, ts| DefId, Vec<TyId> => cx.by_ref_param(d, &ts);
            canon: |t| TyId => cx.canon(t);
            closure_type: |d| DefId => cx.closure_type(d);
            counted_throwing: |at| velt_common::Span => cx.counted_throwing(at);
            finally_may_throw: |d| DefId => cx.finally_may_throw(d);
            instance_throws: |d, ts| DefId, Vec<TyId> => cx.instance_throws(d, &ts);
            slot_can_throw: |d, slot| DefId, u32 => cx.slot_can_throw(d, slot);
            value_throws: |t| TyId => cx.value_throws(t);
            closure_parent: |d| DefId => cx.closure_parent(d);
            cycle_class: |d| DefId => cx.cycle_root(d);
            collected: |d| DefId => cx.collected_root(d);
            collections_run_code: |()| () => cx.collections_run_code();
            never_made: |d| DefId => cx.never_made_def(d);
            no_cause: |d| DefId => cx.no_cause(d);
            returns_literals: |d| DefId => cx.returns_literals(d);
            returns_plain: |d| DefId => cx.returns_plain_tuples(d);
            cycle_roots: |()| () => cx.lw().cycle_roots();
            has_cycle_roots: |()| () => cx.lw().has_cycle_roots();
            traces_any: |()| () => cx.traces_any();
            never_taken: |()| () => cx.lw().never_taken();
            cpu_check: |d| DefId => cx.cpu_check(d);
            debug_info: |()| () => cx.debug.is_some();
            debug_std: |()| () => cx.debug_std;
            entry_no_steps: |()| () => cx.entry_takes_no_steps();
            has_primitives: |()| () => cx.has_primitives();
            no_await_steps: |()| () => cx.takes_no_steps();
            primitive_below: |d| DefId => cx.primitive_below(d);
            rest_closure: |d| DefId => cx.rest_closure(d);
            sketches: |()| () => cx.sketches();
            spelling: |t| TyId => cx.spell_type(t);
            c_agg: |t| TyId => cx.lw().agg_of(t);
            class_id_word: |t, i| TyId, bool => cx.class_id_word(t, i);
            class_key: |d| DefId => cx.class_key(d);
            class_record: |d| DefId => cx.class_record(d);
            disposed_link_slot: |d| DefId => cx.disposed_link_slot(d);
            drop_may_dispose: |t| TyId => cx.drop_may_dispose(t);
            drops_dispose: |t| TyId => cx.drops_dispose(t);
            dyn_members_of: |d| DefId => cx.lw().dyn_members_of(d);
            dyn_modes: |d, slot| DefId, u32 => cx.dyn_modes(d, slot);
            env: |d, ts| DefId, Vec<TyId> => cx.env_agg(d, &ts);
            field_assigned: |d, i| DefId, u32 => cx.place_names_field(d, i);
            hook_writes: |()| () => cx.hook_writes(false);
            variable_hook_writes: |()| () => cx.hook_writes(true);
            held_fn: |at| velt_common::Span => cx.held_fn_at(at);
            narrow_identity: |()| () => cx.narrow_identity();
            keeps_param: |d, i| DefId, u32 => cx.keeps_param(d, i);
            quiet: |d, level| DefId, u32 => cx.quiet_as(d, level_of(level)?);
            stores: |of| Option<(DefId, Vec<TyId>)> => {
                let (d, ts) = of?;
                let callee = cx.callee_id(d, &ts);
                cx.summary_of(callee)
            };
            value_params: |d, args| DefId, usize => cx.value_param_bits_of(d, args);
            writes: |d| DefId => cx.fn_writes_of(d, false);
            variable_writes: |d| DefId => cx.fn_writes_of(d, true);
            ext_impl: |d, ts, t| DefId, Option<Vec<TyId>>, TyId => cx.ext_impl_for(d, ts.as_deref(), t);
            extern_rejects: |t| TyId => cx.extern_rejects(t);
            field_rewritten: |t, i| TyId, u32 => cx.field_rewritten(t, i);
            field_written: |t, i, moves| TyId, u32, bool => cx.field_written_as(t, i, moves);
            loose_may_write: |t, i| TyId, u32 => cx.loose_may_write(t, i);
            fn_replaceable: |t| TyId => cx.fn_replaceable_in(t);
            fn_view: |t| TyId => cx.fn_view(t);
            foreign: |t| TyId => cx.foreign_ty(t);
            frame: |d, ts| DefId, Vec<TyId> => cx.async_info(d, &ts);
            generic_union_boxed: |d| DefId => cx.generic_union_boxed(d);
            global: |n| String => cx.global_def(&n);
            generated_body: |d, ts| DefId, Vec<TyId> => cx.generated_body(d, &ts);
            has_adapters: |()| () => cx.has_adapters();
            has_header: |d| DefId => cx.has_header(d);
            has_lock_set: |()| () => cx.has_lock_set();
            has_subclasses: |d| DefId => cx.has_subclasses(d);
            held_fns: |()| () => cx.held_fns();
            hidden_wrapper_env: |()| () => cx.hidden_wrapper_env_agg();
            holds_mutex: |t, depth, atomic| TyId, u32, bool => cx.holds_mutex(t, depth, atomic);
            inherits_clone: |t| TyId => cx.inherits_clone(t);
            json_error: |()| () => cx.json_error_def();
            keeps_this: |d| DefId => cx.keeps_this(d);
            key_order: |d| DefId => cx.key_order(d);
            layout: |t| TyId => cx.value_agg(t);
            literal_order: |at| velt_common::Span => cx.literal_entry(at);
            module_hook: |n| String => cx.lw().module_hook_live(&n);
            needs_drop: |t| TyId => cx.needs_drop(t);
            new_tags: |from, to| TyId, TyId => cx.lw().new_tags(from, to);
            tracked: |t| TyId => cx.tracked(t);
            object: |t| TyId => cx.obj_agg(t);
            own_clone: |t| TyId => cx.own_clone(t);
            own_to_primitive: |t| TyId => cx.lw().own_to_primitive(t);
            per_object: |d| DefId => cx.per_object(d);
            prelude_error: |()| () => cx.prelude_error();
            prelude_proxy_ty: |()| () => cx.prelude_proxy_ty();
            proxy_loaded: |()| () => cx.proxy_loaded;
            reaches_fn: |t| TyId => cx.reaches_fn(t);
            referring_closures: |t| TyId => cx.referring_closures(t);
            refers: |t| TyId => cx.refers(t);
            returns_lazy: |d| DefId => cx.returns_lazy(d);
            lazy_hands: |d| DefId => cx.lazy_hands(d);
            clone_rings: |t| TyId => cx.clone_rings(t);
            tested_for: |t, n| TyId, String => cx.tested_for(t, &n);
            viewed_as_both: |a, b| TyId, TyId => cx.lw().viewed_as_both(a, b);
            written_tags: |ts| Vec<TyId> => cx.lw().written_tags(ts);
            keeps_param: |d, i| DefId, u32 => cx.keeps_param(d, i);
            cast_adds: |n| String => cx.cast_adds(&n);
            settle: |t| TyId => cx.settle_agg(t);
            shared_box: |t| TyId => cx.shared_box(t);
            slot: |d| DefId => cx.lw().slot_of(d);
            slot_reassigned: |d| DefId => cx.lw().slot_reassigned(d);
            slot_target: |t| TyId => cx.slot_target(t);
            std_def: |n| String => cx.prelude_def(&n);
            std_module: |n| String => cx.std_module_loaded(&n);
            subclass_text: |t, hint| TyId, bool => cx.lw().subclass_text(t, hint);
            subclasses: |d| DefId => cx.subclasses(d);
            tla_mark: |()| () => cx.tla_mark();
            tracks_by_arg: |d| DefId => cx.tracks_by_arg(d);
            tracks_caller: |d| DefId => cx.tracks_caller(d);
            type_error_def: |()| () => cx.lw().type_error_def();
            uncopied: |t| TyId => cx.uncopied(t);
            lazy_tuple: |t| TyId => cx.lazy_tuple(t);
            unwind_pads: |()| () => cx.unwind_pads();
            value_of_method: |d| DefId => cx.value_of_method(d);
            view: |t, v| TyId, u32 => cx.view(t, v);
            view_fn: |()| () => cx.view_fn();
            walk_reenters: |t| TyId => cx.walk_reenters(t);
            widen: |t| TyId => cx.widen_agg(t);
            wrapper_env: |()| () => cx.wrapper_env_agg();
            written_as_any: |t| TyId => cx.written_as_any(t);
            any_subclasses: |d| DefId => cx.any_subclasses(d);
            arrow_defaults: |i, t| u32, TyId => cx.arrow_defaults(i, t);
            extra_sources: |t, names| TyId, Vec<String> => cx.extra_sources(t, &names);
            extra_tags: |()| () => cx.extra_tags();
            held_generators: |d| DefId => cx.held_generators(d);
            hook_call_keys: |()| () => cx.hook_call_keys();
            instances_as: |d, base| DefId, TyId => cx.instances_as(d, base);
            own_class_roots: |()| () => cx.lw().own_class_roots();
            symbol_bit: |name| String => cx.symbol_bit(&name);
            typed_array_base: |d| DefId => cx.lw().typed_array_base(d);
        }
    }

    /// A function without code, for what only a function asks.
    fn lw(&mut self) -> FnLower<'_, 'h> {
        FnLower::bare(self, vec![])
    }
}

fn level_of(level: u32) -> Option<Quiet> {
    [Quiet::Strict, Quiet::Borrows]
        .into_iter()
        .find(|q| *q as u32 == level)
}

/// The std hook `of` names.
fn hook_named(of: &Said) -> Option<&'static Hook> {
    let name = String::unsay(of)?;
    HOOKS.iter().find(|h| h.name == name)
}

/// Prints how the questions of the pass do when asked again, where `VELT_ASKED_AGAIN` asks for it.
pub(in crate::lower) fn report(
    cx: &mut Cx,
    asked: &rustc_hash::FxHashMap<crate::lower::FuncId, crate::lower::record::Asked>,
) {
    if std::env::var_os("VELT_ASKED_AGAIN").is_some() {
        eprint!("{}", cx.check_again(asked));
        for at in crate::lower::record::early_answers() {
            eprintln!("again-early {at}");
        }
    }
}

/// TRIAL: each distinct question once, each function up to its first other answer.
pub(in crate::lower) fn trial_ask(
    cx: &mut Cx,
    asked: &rustc_hash::FxHashMap<crate::lower::FuncId, crate::lower::record::Asked>,
) {
    let start = std::time::Instant::now();
    let _quiet = crate::lower::record::pause();
    let mut known: rustc_hash::FxHashMap<&crate::lower::record::Question, bool> = Default::default();
    let mut kinds: rustc_hash::FxHashMap<&'static str, (usize, usize, u128)> = Default::default();
    let (mut all, mut hold) = (0usize, 0usize);
    let times = std::env::var_os("VELT_TRIAL_KINDS").is_some();
    let mut order: Vec<_> = asked.iter().collect();
    order.sort_by_key(|(f, _)| f.0);
    for (_, a) in &order {
        let mut ok = a.own.is_none();
        for q in a.questions.iter() {
            all += 1;
            let holds = *known.entry(q).or_insert_with(|| {
                let t = times.then(std::time::Instant::now);
                let now = cx.ask_again(q.0, &q.1);
                let holds = now.as_ref() == Some(&q.2);
                let k = kinds.entry(q.0).or_default();
                k.0 += 1;
                k.1 += usize::from(!holds);
                k.2 += t.map_or(0, |t| t.elapsed().as_micros());
                holds
            });
            if !holds {
                ok = false;
                break;
            }
        }
        hold += usize::from(ok);
    }
    eprintln!(
        "velt-trial: {} functions, {hold} hold; {all} questions, {} distinct, asked in {:.1} ms",
        order.len(),
        known.len(),
        start.elapsed().as_secs_f64() * 1e3
    );
    if times {
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|(_, k)| std::cmp::Reverse(k.2));
        for (what, (n, other, us)) in kinds.iter().take(25) {
            eprintln!("velt-trial:   {what} {n} other {other} {us} us");
        }
    }
}
