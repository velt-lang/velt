//! Expression checking (bidirectional: `exp` is the type demanded by context, if any).
//! One submodule per concern.

mod abstract_ctor;
mod access;
mod accessor_rmw;
mod added_props;
mod any_apply;
mod any_hints;
mod any_key_write;
pub(crate) mod any_nested_unions;
mod any_prim;
mod any_promise_cast;
mod any_promise_members;
mod any_record_cast;
pub(crate) mod any_text;
mod arg_order;
pub(crate) mod args;
mod args_rounds;
mod array_arg_infer;
mod array_callback_arg;
mod array_ctor;
mod array_elems;
mod array_rest;
mod arrow_defaults;
mod arrow_result_core;
mod asserted_rmw;
mod assertion_overlaps;
mod assertion_shares;
mod assign;
mod assign_checks;
mod assign_effects;
mod assign_local;
pub(crate) mod assign_paths;
mod assign_pattern;
mod assign_start;
mod async_defaults;
mod atomic;
mod bigint_call;
mod bound_values;
pub(crate) mod catch_any;
pub(crate) mod catch_as_written;
pub(crate) mod catch_kept;
mod catch_throws;
pub(super) mod concat_hint;
mod left_out_slots;
mod lit_members;
mod literal_canon;
mod never_call;
mod never_write;
mod range_faults;
mod raw_memory;
mod readonly_array_cast;
pub(crate) mod readonly_nested;
mod record_widen;
mod rethrow;
mod surrounded_defaults;
mod thread_local;
pub(crate) use assign_pattern::REPORTED;
mod attempt;
pub(crate) mod await_cleared;
mod await_union;
mod brand_members;
mod builtins;
mod c_function;
mod c_varargs;
mod call;
mod call_apply;
mod call_signature;
mod callable;
mod callables;
mod callback;
mod callback_sig;
mod callback_wrap;
mod called_field;
mod cast_errors;
mod cast_literal;
mod cast_member;
mod cast_member_held;
mod cast_null;
mod chain;
mod class_bound;
pub(super) mod closure;
mod closure_captures;
mod closure_finish;
mod closure_members;
mod closure_sig;
mod coerce;
mod coerce_fns;
mod coerce_generic;
mod coerce_mismatch;
mod coerce_vars;
mod comparable_cast;
mod concat_sub_value_of;
mod console_format;
mod console_format_value;
mod const_params;
mod constraints;
mod construct;
mod conversions;
pub(crate) mod converted_params;
pub(crate) mod converted_results;
mod ctor_any;
mod ctor_any_fits;
pub(crate) mod ctor_locals;
mod ctor_name;
mod ctor_objects;
mod ctor_values;
pub(super) mod default_args;
mod differing_objects;
mod discriminated;
mod discriminated_cast;
mod dispose_call;
mod division;
mod dom_globals;
mod dom_values;
pub(crate) mod downcast;
pub(crate) use differing_objects::{is_object_literal, ObjectElems};
mod dynamic;
mod dynamic_arith;
mod dynamic_compare;
mod dynamic_concat;
mod dynamic_delete;
mod dynamic_discriminants;
mod dynamic_enum;
mod dynamic_fill;
pub(crate) mod dynamic_fn_views;
mod dynamic_in;
mod dynamic_member;
mod dynamic_members;
mod dynamic_narrow;
mod dynamic_optional;
mod dynamic_relational;
mod dynamic_rmw;
mod dynamic_same_fn;
mod dynamic_whole;
mod dynamic_write;
mod dynamic_write_views;
mod elem_from_any;
mod element_store;
mod element_value;
mod empty_element;
mod enum_values;
mod env_globals;
mod generic_dynamic;
mod identity_eq;
mod kept_elems;
mod native_callback;
mod native_handle_args;
mod overload_set_casts;
mod overload_sets;
mod plain_try;
mod proxy_getters;
mod shared_props;
mod static_call;
mod storage_floats;
mod to_primitive_text;
pub(crate) use dynamic_arith::TAG_NUMBER;
pub(crate) use env_globals::NODE_GLOBALS;
pub(crate) use overload_any::OverloadAny;
pub(crate) use primitive_statics::primitive_this;
pub(crate) use printable::note_printable;
mod array_view_cast;
pub(crate) mod await_value;
mod checked_key;
mod delete_optional;
mod dynamic_fn_throws;
mod dynamic_generator;
mod error_message;
mod error_slots;
mod error_view;
mod errors;
mod eval_effects;
mod fn_array;
mod fn_bind;
mod fn_bounds;
mod fn_casts;
mod fn_keys;
mod fn_refs;
mod fn_shape;
mod fn_union_call;
mod fn_widen;
mod frameless_fn;
mod frozen;
mod frozen_array;
mod frozen_write;
mod gen_closure;
mod gen_value;
mod generator_widen;
pub(crate) use dynamic_fn_throws::DynFnState;
mod generic_conversions;
pub(crate) mod generic_instance;
mod generic_member;
mod generic_spread;
mod generic_values;
mod getter_only;
mod guard_callback;
mod hand_back;
mod held_order;
mod hidden_nothings;
mod hoist;
mod hook_call;
pub(crate) mod iface_adapt;
pub(crate) mod iface_adapt_dynamic;
mod iface_adapt_fns;
mod iface_adapt_promise;
pub(crate) mod iface_adapt_slots;
mod iface_call;
pub(crate) mod iface_field;
pub(crate) mod iface_from_object;
mod iface_nested;
pub(super) mod iface_notes;
mod iface_object;
mod iface_object_setters;
mod iface_object_throws;
mod iface_overload_impls;
mod iface_param_links;
mod iface_slot;
pub(crate) mod iface_write;
mod in_any_key;
mod in_keys;
mod in_member_keys;
mod in_place_chain;
mod in_std_types;
pub(crate) use in_std_types::ProgramValued;
mod index_keys;
pub(crate) mod index_locals;
mod indexers;
mod int32;
mod intrinsics;
mod joined_nothings;
mod js_list;
mod json_callbacks;
mod json_layout;
mod json_value;
pub(crate) mod jsx;
mod kept_casts;
mod key_casts;
mod key_consts;
mod key_index;
mod key_order_sites;
mod key_tests;
mod late_let_update;
mod lit;
mod literal_iface;
mod literal_keys;
mod literal_receiver;
mod literal_reserved_keys;
mod literal_this;
mod literal_this_result;
mod protected;
mod species;
mod timer_task;
mod tuple_to_array;
mod tuple_view_cast;
pub(crate) use literal_this::{is_arrow, stored_method_error, StoredWhy};
mod hidden_entry;
mod json_errors;
mod literal_types;
mod literal_union_cast;
mod literal_union_compare;
mod logical_stmt;
mod logical_write;
mod matching;
mod math_f32;
mod math_minmax;
mod maybe_promise;
mod maybe_undefined;
pub(crate) mod member;
mod member_cast;
mod member_errors;
mod member_fields;
mod member_keys;
mod method;
mod method_call;
mod method_default;
mod method_optional_call;
mod method_value;
mod mixed_array;
mod names;
mod namespaces;
mod narrowing_casts;
mod nested_member;
mod never_fns;
mod never_null;
mod never_operand;
mod nothing_casts;
mod nothing_slot;
mod num_array;
mod number_records;
mod numbers;
mod object;
mod object_arg_infer;
mod object_assign;
mod object_assign_new;
mod object_assign_order;
pub(crate) mod object_builtins;
mod object_copy;
mod object_define;
mod object_frozen;
pub(crate) mod object_keys;
mod object_method;
mod object_own;
mod object_prototypes;
mod object_test;
mod object_text;
mod object_values;
mod object_view_cast;
mod operator_assign;
mod operator_bigint;
mod operator_simd;
mod operators;
mod ops;
mod optional_chain;
mod optional_fn_call;
mod ordering;
mod overload_any;
mod overload_arg;
mod overload_call;
mod overload_parts;
mod param_member;
mod param_present;
mod param_promise;
mod past_end;
mod per_use;
mod primitive_statics;
mod printable;
mod process;
mod promise_array;
mod promise_new;
mod promise_same;
pub(crate) mod promise_then;
mod promise_then_union;
mod promise_tuple;
mod promise_union;
mod prop_values;
pub(crate) mod proxy;
mod proxy_call;
mod proxy_field_errors;
pub(crate) mod proxy_method_values;
mod proxy_record_errors;
mod proxy_refusals;
mod proxy_trap_adapt;
mod push_held;
mod push_items;
mod push_rule;
mod record;
mod record_call;
mod record_compound;
mod record_literal;
mod record_logical;
mod record_present;
mod record_props;
mod record_shaped;
mod record_view;
mod record_view_cast;
mod regex_args;
mod regex_overrides;
mod regexp_match_reads;
mod rejecting_objects;
mod replacer_rest;
mod rest_forms;
mod rest_param_tuple;
mod rest_shapes;
mod rest_tuple;
mod rest_wrappers;
mod run_time_accessors;
mod sentinel;
mod setters;
mod signature_part;
mod signature_slots;
mod simd_call;
mod slot_results;
pub(crate) mod spawn_options;
pub(crate) mod spawn_promises;
mod spread;
mod spread_args;
mod spread_array;
mod spread_cond;
mod spread_lost;
mod spread_optional;
mod spread_param;
mod spread_posts;
mod spread_proxy;
mod spread_reads;
mod spread_symbols;
mod static_accessor;
pub(crate) mod static_copy;
pub(super) mod str_index;
pub(super) mod str_index_uses;
mod struct_lit_removed;
mod structured_clone;
mod supers;
mod symbol_keys;
mod symbol_record;
mod sync;
mod system_args;
pub(crate) mod tasks;
mod ternary;
mod thenable_test;
mod this_closures;
mod this_fn_call;
mod this_fn_expr;
mod this_param;
mod this_type;
mod three_state;
mod throws_mismatch;
mod top_level_await;
pub(crate) mod trial_frames;
pub(super) mod trial_memo;
mod truthiness;
mod truthiness_errors;
mod tuple_reads;
mod tuple_rest_lit;
mod tuple_rest_reads;
mod tuple_text;
mod type_tests;
mod typeof_member;
mod unary;
mod uninferred;
mod union_array_view;
mod union_coerce;
mod union_compound;
mod union_context;
mod union_iface;
mod union_ordering;
mod union_text;
mod union_view;
mod union_write;
mod unique_symbol_eq;
mod unset_tests;
mod value_of;
mod viewed_elements;
pub(crate) mod virtual_defaults;
mod void_results;
mod widen_fresh;
pub(crate) mod widening_consts;
pub(crate) mod written_literals;
mod written_order;

use velt_common::Span;
use velt_syntax::ast;

use super::{any_fallback, FnCx, Want};
use crate::hir::{self, TyId, TyKind};
pub(crate) use args::deferred;
pub(crate) use async_defaults::set_throw_srcs;
pub(crate) use atomic::static_atomic_init;
pub(crate) use call_apply::{is_member_read, read_root};
pub(crate) use callables::{callable_writes, PendingWrites};
pub(crate) use cast_member::CastTest;
pub(crate) use kept_casts::{tested_init_cast, KeptCast};
pub(crate) use key_tests::decide as key_reads_decide;
pub use key_tests::{KeyBodies, KeyBody, KeyUse};
pub(crate) use native_handle_args::CCall;
pub(crate) use optional_chain::in_optional_chain;

impl FnCx<'_, '_> {
    /// Check `e` against `exp`, converting (`WrapSome`/`Upcast`/`ToDyn`) or reporting a mismatch.
    pub fn expr_coerce(&mut self, e: &ast::Expr, exp: TyId, want: Want) -> hir::Expr {
        // A `null` cast to `T | undefined` is that `null` as an `any` (cast_null.rs).
        if self.cx.dynamic(exp).is_some() || self.cx.ty.nothing_of(exp) == Some(hir::Nothing::Both)
        {
            let null = |s: &mut Self| {
                let null = setters::synth(ast::ExprKind::Lit(ast::Lit::Null), e.span);
                s.expr_coerce(&null, exp, Want::Move)
            };
            if let Some(h) = self.or_cast_null(e, null, |s, e| s.expr_coerce(e, exp, want)) {
                return h;
            }
        }
        let h = match self.adapted_fn_value(e, exp) {
            Some(h) => h,
            None => self.expr(e, Some(exp), want),
        };
        self.coerce(h, exp)
    }

    /// [`Self::expr_coerce`] of the first value of a variable of type `exp`, which narrows it.
    pub(crate) fn initial_value(&mut self, e: &ast::Expr, exp: TyId) -> hir::Expr {
        // (`adapted_fn_value` and `or_cast_null` have no call of an overloaded function.)
        let call = matches!(e.kind, ast::ExprKind::Call { .. } | ast::ExprKind::Await(_));
        if !call || !self.narrows_when_stored(exp) {
            return self.expr_coerce(e, exp, Want::Move);
        }
        let h = self.expr(e, Some(exp), Want::Move);
        let h = self.stored_overload(h, exp);
        self.coerce(h, exp)
    }

    fn unsupported_expr(&mut self, what: &str, span: Span) -> hir::Expr {
        self.cx.err(format!("{what} are not supported yet"), span);
        self.error_expr(span)
    }

    /// `exp` with a surrounding `| null` removed (the value is wrapped after checking).
    pub fn hint(&self, exp: Option<TyId>) -> Option<TyId> {
        exp.map(|t| self.cx.ty.core(t).unwrap_or(t))
    }

    pub fn expr(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        crate::check_work::add_expr_check();
        let outer = std::mem::take(&mut self.call_temps);
        // The standard library's own code has no such `any` (`any_fallback`).
        let node =
            (!self.any_uses.off).then(|| self.any_node(e.span, any_fallback::always_converted(e)));
        let h = self.with_json_value(e, |s| s.expr_kind(e, exp, want));
        let h = self.missing_in_call(e, h);
        let h = self.missing_json(e, h);
        let made = node.map(|node| self.any_node_end(e.span, node));
        // A value typed by error-set variables (a rejection reason): its set must be known
        // (`throws::var_known`).
        self.cx.value_typed_by_vars(h.ty);
        // A check by units: std's traps as this round's seeds give them (`seeded_trap_value`).
        let h = self.seeded_trap_value(h);
        let temps = std::mem::replace(&mut self.call_temps, outer);
        let h = self.with_lets(temps, h);
        // `s.add(x)`: the receiver it hands back, read as `want` says (`hand_back`).
        let h = self.hand_back_want(h, want);
        // An `f32` that the body joins with a number (`number_reads`).
        let h = self.read_as_number(h, e.span);
        // An integer from the standard library is a number in user code (`numbers`).
        let h = self.std_number(h);
        // An `any | null` (a generic `T | undefined` with `T = any`: `Map.get`, `find`, an
        // optional field) is an `any` in user code, as in TypeScript.
        let h = self.collapse_dynamic_option(h);
        // A generic union holding `null` / `undefined` through a member, in its written form.
        let h = self.flatten_hidden_nothings(h);
        // A string a test found to be an enum's member, where one is wanted (`enum_values`).
        let h = self.tested_enum(e, h, exp);
        // The operand of a reflective operation sees a class instance brand's class.
        let h = match !self.instance_args.is_empty() && self.instance_args.contains(&e.id) {
            true => self.unbrand_instance(h),
            false => h,
        };
        let h = self.shown_value(h, e.span);
        let h = self.void_read(h, exp, want);
        self.note_key_alternative(e, &h);
        if self.logical_lhs.last() == Some(&e.span) {
            self.logical_lhs_tys.insert(e.span, h.ty);
        }
        if want == Want::Move {
            // `const t = (K ?? d)!`, `K!.a`, `N.a`: what a module constant gives taken over.
            self.per_use_taken(e, h.ty);
        }
        if self.cx.recording() {
            // Function values show their parameter names (`(x: i64) => string`).
            let shown = self.shown_ty(&h);
            self.cx.rec_ty(e.span, shown);
        }
        match made {
            Some(made) => self.any_operand(h, e.span, want, made),
            None => h,
        }
    }

    fn expr_kind(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        use ast::ExprKind as A;
        let span = e.span;
        self.keep_tested_casts(e);
        self.note_key_uses(e, exp);
        if let Some(h) = self.literal_typed(e, exp) {
            return h;
        }
        // A `push` whose type is joined with others' (a `?:` branch, an element of an array
        // literal with no number element type, through the literals written there), an awaited
        // one, and one where `void` is expected (`mb?.push(1)` too, whose call sees no expected
        // type) give nothing.
        let typed = exp.is_some_and(|t| {
            matches!(self.cx.ty.kind(t), TyKind::Tuple(_))
                || self
                    .cx
                    .ty
                    .array_elem(t)
                    .is_some_and(|x| self.cx.ty.is_numeric(x))
        });
        let mut pushes = vec![];
        push_rule::void_push_operands(e, typed, &mut pushes);
        if self.expects_nothing(exp) {
            push_rule::push_calls(e, &mut pushes);
        }
        self.void_pushes.extend(pushes);
        if matches!(e.kind, A::Call { .. } | A::New { .. } | A::Assign { .. }) {
            self.note_effect();
        }
        if let Some(h) = self.short_circuit(e, exp, want) {
            return h;
        }
        if let Some(h) = self.per_branch_expr(e, span) {
            return h;
        }
        match &e.kind {
            A::Lit(l) => self.lit(l, exp, span, false),
            A::Template { quasis, exprs } => self.template(quasis, exprs, span),
            A::Ident(id) if id.name == velt_syntax::ARRAY_HOLE => {
                self.cx.err(
                    "a hole in an array literal (`[1, , 2]`) is only allowed in a destructuring assignment (`[a, , b] = xs`); write `undefined`",
                    span,
                );
                self.error_expr(span)
            }
            // A property already reported (`assign_pattern::reject_cover_inits`).
            A::Ident(id) if id.name == assign_pattern::REPORTED => self.error_expr(span),
            A::Ident(id) => match self.kind_name_value(id, exp, want) {
                Some(h) => h,
                None => self.ident_expr(id, exp, want),
            },
            A::This => self.this_expr(want, span),
            A::Super => {
                self.cx.err(
                    "`super` can only be used as `super(...)` in a constructor, `super.method(...)`, `super.x` of an accessor or `super[Symbol.split](...)`",
                    span,
                );
                self.error_expr(span)
            }
            A::Unary { op, expr } => self.unary(*op, expr, exp, span),
            A::Binary { op, lhs, rhs }
                if matches!(op, ast::BinaryOp::Or | ast::BinaryOp::Nullish) =>
            {
                self.logical_lhs.push(lhs.span);
                let h = self.binary(*op, lhs, rhs, exp, want, span);
                self.logical_lhs.pop();
                h
            }
            A::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, exp, want, span),
            A::Assign {
                op: Some(op),
                target,
                value,
            } if self.late_let_rmw(e) => self.late_let_compound(*op, target, value, exp, span),
            A::Assign { op, target, value } => self.assign_value(*op, target, value, exp, span),
            A::Update { op, prefix, target } if self.late_let_rmw(e) => {
                self.late_let_update(*op, *prefix, target, exp, span)
            }
            A::Update { op, prefix, target } => self.update(*op, *prefix, target, true, span),
            A::Cond { cond, then, els } => self.ternary(cond, then, els, exp, span),
            A::Comma(items) => self.comma(items, exp, want, span),
            // A member call that may pass its object to a function taking `this` (this_fn_call.rs).
            A::Call {
                callee,
                type_args,
                args,
                optional,
            } if self.this_fn_call_site(callee, type_args, args, *optional) => {
                // `o?.a.m?.(x)`: a `?.` link below the callee's object short-circuits the whole
                // call (chain.rs); the callee's own (`o?.m?.(x)`) is this_fn_call.rs's.
                if *optional {
                    if let Some(h) = self.short_circuit_call(e, exp) {
                        return h;
                    }
                }
                self.this_fn_member_call(callee, args, *optional, span)
            }
            A::Call {
                callee,
                type_args,
                args,
                optional,
            } if !*optional && args.iter().any(|a| matches!(a.kind, A::Spread(_))) => {
                self.call_spreading(callee, type_args, args, exp, span)
            }
            // A destructuring default (`pattern_defaults::undefined_or`): applies on `undefined`.
            A::Call { callee, args, .. }
                if args.len() == 2
                    && matches!(&callee.kind, A::Ident(i) if i.name == super::pattern_defaults::UNDEFINED_OR) =>
            {
                self.undefined_or(&args[0], &args[1], exp, span)
            }
            A::Call { callee, args, .. } if matches!(&callee.kind, A::Ident(i) if i.name == super::REST_SYMBOLS) => {
                self.rest_symbols((&args[0], &args[1]), &args[2..], span)
            }
            // `Object.assign` onto a variable or field path gives that place itself, used as
            // the consumer wants it (`const r = Object.assign(t, s)` names `t`'s object).
            A::Call {
                callee,
                type_args,
                args,
                optional: false,
            } if self.object_assign_callee(callee) => match self.callable_assign(e, exp, span) {
                Some(h) => h,
                None => match self.deferred_assign(args, exp, span) {
                    Some(h) => h,
                    None => self.object_assign_value(type_args, args, (exp, want), span),
                },
            },
            A::Call { callee, args, .. } if this_type::is_this_satisfies(callee, args) => {
                self.this_satisfies(e, want, exp, span)
            }
            A::Call {
                callee,
                type_args,
                args,
                optional,
            } => {
                let outer = std::mem::take(&mut self.fresh_call);
                let called = self.generic_guard_called(callee, args, span);
                let given = called.as_ref().map_or(&args[..], std::slice::from_ref);
                let call = self.call(callee, type_args, given, *optional, exp, span);
                let call = match *optional {
                    true => call,
                    false => self.narrowed_by_guard(callee, args, exp, call, span),
                };
                let inferred = std::mem::replace(&mut self.fresh_call, outer);
                self.note_widening_call(e, callee, inferred && type_args.is_empty());
                self.predicate_checked(call, span)
            }
            A::New { class, args } => {
                let outer = self.note_never_args(args);
                let written = self.cx.fn_sites.value_args.len();
                self.note_written_args(class, args);
                let h = self.new_expr(class, args, exp, span);
                self.cx.fn_sites.value_args.truncate(written);
                self.f.never_args = outer;
                // Keys holding an overload set would compare by identity (`overload_sets.rs`).
                match self.reject_set_keys(h.ty, span) {
                    true => self.error_expr(span),
                    false => h,
                }
            }
            // `x as never` and `x!` of a parameter declared `never` (never_params.rs).
            A::Cast { expr, .. } | A::NonNull(expr) if self.is_never_param(e) => {
                self.expr(expr, None, want)
            }
            A::Member { object, prop, .. } if self.is_never_param(object) => {
                self.never_member(&prop.name, prop.span)
            }
            A::Index { object, index, .. } if self.is_never_param(object) => {
                self.cx
                    .err("a value of type `never` has no elements", index.span);
                self.error_expr(span)
            }
            A::Member {
                object,
                prop,
                optional,
            } => match self.prototype_read(object, prop, *optional, span) {
                Some(h) => h,
                None => match self
                    .ctor_name_read(object, prop, span)
                    .or_else(|| self.ctor_value_read(object, prop, *optional, span))
                {
                    Some(h) => h,
                    None if prop.name.starts_with("[Symbol.") => {
                        match self.symbol_record_member(object, prop, span) {
                            Some(h) => h,
                            None => self.member(object, prop, *optional, exp, want, span),
                        }
                    }
                    None => self.member(object, prop, *optional, exp, want, span),
                },
            },
            A::Index {
                object,
                index,
                more,
                optional,
            } => match more.is_empty() {
                true => {
                    let h = self.index_expr(object, index, *optional, exp, want, span);
                    self.note_keyed_read(object, index, &h);
                    h
                }
                false => self.multi_index_expr(object, index, more, *optional, span),
            },
            A::Arrow { .. } => self.closure(e, exp, true),
            A::Function(d) => self.function_expr(d, exp, span),
            A::Array(elems) => self.array_lit(elems, exp, span),
            A::NumArray(n) => self.num_array(n, exp, span),
            A::Object(props) => {
                self.per_use_spreads(props);
                match self.reject_cover_inits(props) {
                    Some(props) => self.object_lit(&props, exp, span),
                    None => self.object_lit(props, exp, span),
                }
            }
            A::StructLit { name, props } => self.struct_lit(name, props, exp, span),
            A::Spread(_) => self.unsupported_expr("spread arguments (`f(...xs)`)", span),
            A::Await(inner) => {
                self.await_asks(inner, exp, span);
                self.await_expr(inner, exp, span)
            }
            A::Yield { arg, delegate } => self.yield_expr(arg.as_deref(), *delegate, span),
            // `xs as const`: TS narrows the type to literals and `readonly`; the value is the
            // same (`readonly_arrays::as_const`).
            A::Cast { expr, ty } if member::is_as_const(ty) => self.as_const(expr, exp, want),
            // `o as this` in a method declared `: this`: a plain cast, noted for a `const`
            // holding it that the method returns (`this_type::asserted_return`).
            A::Cast { expr, ty } if self.is_this_assertion(expr, ty) => {
                let h = self.cast(expr, ty, want, span);
                self.this_cast_spans.insert(h.span);
                h
            }
            A::Cast { expr, ty } => {
                self.cast_asks(expr, ty);
                self.cast(expr, ty, want, span)
            }
            A::InstanceOf { expr, ty } => self.instanceof(expr, ty, span),
            A::Paren(inner) => self.expr(inner, exp, want),
            A::Unsafe(inner) => self.unsafe_expr(inner, exp, want),
            A::NonNull(inner) => self.non_null(inner, exp, want, span),
            A::Jsx(el) => self.jsx(el),
        }
    }
}
