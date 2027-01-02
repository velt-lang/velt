//! The rows of the hook table for operations on `any` values holding objects: their text
//! (any_text.velt), a record view (any_record.velt), operators (any_ops.velt) and classes as
//! values (class_object.velt), and what the program's code called by `JSON.stringify` threw
//! (json_fault.velt), and a program's own symbol as a key of an `any` (any_sym.velt); `Object.*`
//! and spreads are object_hooks.rs's. Kept apart from
//! the rest of the table ([`super`]), which [`with_any_hooks`] gives on, with these rows after it,
//! to `with_object_hooks!`.

/// `with_object_hooks!` over the rows given, then the `any` operations'.
macro_rules! with_any_hooks {
    ($($rows:tt)*) => {
        with_object_hooks! {
            $($rows)*
            /// Whether the conversion from `any` about to build an object from members nears the
            /// end of the stack (stack.velt): a value nested too deep to convert (#2422).
            any_stack_out => lang_hooks_stack, "stackNearlyOut", sig(() -> bool), lowered, constructs(Dynamic);
            // any_memo.velt: what one conversion from `any` built, so a cyclic value converts to
            // a cyclic one (#2422).
            /// What was built from `(src, type id)` by the conversion whose memo's word is at
            /// `memo`, else 0 with the new object `made` recorded.
            any_memo_take => lang_hooks_any_memo, "anyMemoTake", sig((usize, usize, u64, usize) -> usize), lowered, constructs(Dynamic);
            /// How many objects the conversion whose memo's word is at `memo` has built.
            any_memo_built => lang_hooks_any_memo, "anyMemoBuilt", sig((usize) -> usize), lowered, constructs(Dynamic);
            /// Forgets the objects it built after so many: they were dropped.
            any_memo_forget => lang_hooks_any_memo, "anyMemoForget", sig((usize, usize) -> void), lowered, constructs(Dynamic);
            /// Gives back the table of the memo whose word is at `memo`, if it made one.
            any_memo_free => lang_hooks_any_memo, "anyMemoFree", sig((usize) -> void), lowered, constructs(Dynamic);
            // any_text.velt: the text of an `any` (`velt_sema` `any_text.rs`); lowering keeps one
            // instance of each and passes the call site (`velt_vir` `track_caller.rs`).
            /// `String(v)` and `${v}` of an `any`: sema writes the dispatch over the program's classes.
            any_string => lang_hooks_any_text, "anyString", sig((&any, &string) -> string throws TypeError), lowered;
            /// `v + ""` / `s += v` of an `any` (hint `"default"`): sema writes the class dispatch.
            any_concat_text => lang_hooks_any_text, "anyConcatText", sig((&any, &string) -> string throws TypeError), lowered;
            /// `any_concat_text` of a value no class method of the program writes.
            any_concat_plain => lang_hooks_any_text, "anyConcatPlain", sig((move any, &string) -> string throws TypeError), lowered;
            /// The text of what a `toString()`, `valueOf()` or `[Symbol.toPrimitive]` returned.
            any_prim_text => lang_hooks_any_text, "anyPrimText", sig((move any, &string) -> string throws TypeError), lowered;
            /// `any_prim_text` of a primitive, `null` for an object (`ToPrimitive` tries the next method).
            any_prim_try => lang_hooks_any_text, "anyPrimTry", sig((move any, &string) -> or_null(string) throws TypeError), lowered;
            /// `String(p)` of a proxy through `any` with a hint: `ToPrimitive` through its traps.
            any_proxy_text => lang_proxy_traps, "proxyText", sig((move any, &string, &string) -> string throws TypeError), lowered;
            /// `ToPrimitive(p, hint)` of a proxy through `any`, through its traps.
            any_proxy_primitive => lang_proxy_traps, "proxyPrimitive", sig((move any, &string, &string) -> any throws TypeError), lowered;
            /// `String(v)` of an `any` holding no class instance with `toString()` or `[Symbol.toPrimitive]`.
            any_text => lang_hooks_any_text, "anyText", sig((move any, &string) -> string throws TypeError), lowered;
            /// `String(r)` of an `any` holding a record, where `Object.create(null)` is called.
            any_record_text => lang_hooks_any_text, "anyRecordText", sig((move any, &string) -> string throws TypeError);
            /// `r + ""` of an `any` holding a record, where `Object.create(null)` is called.
            any_record_concat => lang_hooks_any_text, "anyRecordConcat", sig((move any, &string) -> string throws TypeError);
            /// `xs.join(sep)` and `String(xs)` of an array of `any`, `unknown` or `object` values.
            any_join => lang_hooks_any_text, "anyJoin", sig((move any, &string, &string) -> string throws TypeError), lowered;
            /// `xs.join(sep)` of an `any` `xs` (`velt_sema` `dynamic_member.rs`).
            any_join_method => lang_hooks_any_text, "anyJoinMethod", sig((move any, move any, &string) -> any throws TypeError);
            /// `xs.join()` of an `any` `xs`, with no argument written.
            any_join_none => lang_hooks_any_text, "anyJoinNone", sig((move any, &string) -> any throws TypeError);
            /// The list of `f.apply(self, list)` read at the call (`velt_sema` `dynamic_member.rs`).
            any_apply_list => lang_hooks_any_ops, "anyApplyList", sig((&any, move any) -> any throws union(TypeError, RangeError));
            /// A typed array as that list, in a program that has them.
            typed_apply_list => lang_typed_array_apply_list, "typedApplyList", sig((&any, move any) -> any);
            /// A typed array behind a proxy as that list, in a program that has both.
            typed_proxy_list => lang_typed_array_apply_list, "typedProxyList", sig((&any, &any, move any) -> any throws TypeError);
            /// The same outside a `try`: the error ends the program, with no `throws` for the caller.
            typed_proxy_stop => lang_typed_array_apply_list, "typedProxyStop", sig((&any, &any, move any) -> any);
            proxy_innermost => lang_proxy_traps, "proxyInnermost", sig((&any) -> any), lowered;
            /// The message of a refused write through a proxy, in a program that freezes objects.
            proxy_set_refused => lang_hooks_proxy_delete, "proxySetRefused", sig((&any, &any) -> string), lowered;
            /// `text_type_error` of a message held as `any`, where a proxy's trap may have thrown while the value was converted.
            any_thrown_error => lang_hooks_proxy_delete, "anyThrownError", sig((&any) -> void throws any), lowered;
            /// `proxy_innermost` for the test of a frozen mark before a typed write, `undefined` where the
            /// write runs a `set` trap (velt_sema `frozen_write.rs`).
            proxy_write_innermost => lang_hooks_proxy_delete, "proxyWriteInnermost", sig((&any) -> any), lowered;
            /// Throws the `TypeError` with this message for a write through `any` that was refused.
            write_refused => lang_hooks_frozen, "writeRefused", sig((move string) -> void throws TypeError), lowered, constructs(Refusals);
            /// The same in a program with `Proxy`, where reading the list can run traps.
            proxy_apply_list => lang_proxy_traps, "proxyApplyList", sig((&any, move any) -> any throws union(TypeError, RangeError));
            /// `any_join` with the arrays being joined around it, so a cycle prints as empty text.
            any_join_seen => lang_hooks_any_text, "anyJoinSeen", sig((move any, &string, &mut [any], &string) -> string throws TypeError), lowered;

            // any_record.velt: an `any` holding another object converted to a record (`velt_vir`
            // `any_to_record.rs`), loaded for a program that mentions `Record`
            // (std/prelude/global/record_any.velt).
            /// `x as Record<string, any>` of an `any` holding an object that is no such record: a copy.
            any_to_record_any => lang_hooks_any_record, "anyToRecordAny", sig((&any) -> Record(string, any)), lowered;
            /// `x as Record<string, V>` of such an `any`: `any_to_record_any`, each value a `V`.
            any_to_record => lang_hooks_any_record, "anyToRecord", sig(<A>(&any) -> Record(string, A)), lowered;
            // extra_keys.velt: the keys an object has that its type lacks, kept by the objects of
            // the types a conversion from `any` builds (#5360, `velt_vir` `extra_keys.rs`).
            /// The class of one object's keys its type lacks.
            extra_keys => lang_hooks_extra_keys, "ExtraKeys", class, lowered;
            /// `(src)`: the keys of the object `src` holds that its converted object's type lacks.
            extra_from => lang_hooks_extra_keys, "extraFrom", sig((move any) -> ExtraKeys), lowered, constructs(ExtraKeys);
            /// `(e, key)`: that key's index among those written, -2 for one of the source's, or -1.
            extra_index => lang_hooks_extra_keys, "extraIndex", sig((&ExtraKeys, &string) -> i64), lowered, constructs(ExtraKeys);
            /// `(e, key)`: a share of that key's value, `undefined` where there is none.
            extra_get => lang_hooks_extra_keys, "extraGet", sig((&ExtraKeys, &string) -> any), lowered, constructs(ExtraKeys);
            /// `(e, key, index)`: a share of that key's value.
            extra_at => lang_hooks_extra_keys, "extraAt", sig((&ExtraKeys, &string, i64) -> any), lowered, constructs(ExtraKeys);
            /// `(src, key)`: a share of the value of that key of the source object the object
            /// keeps itself; `undefined` where it has none.
            extra_read => lang_hooks_extra_keys, "extraRead", sig((&any, &string) -> any), lowered, constructs(ExtraKeys);
            /// `(x)`: `Object.keys(x)` of an object that keeps keys its type lacks, for a walk of its
            /// entries (std/reflect/many_names.velt), which only a program with such an object asks.
            extra_listed => lang_hooks_extra_keys, "extraListed", sig((&any) -> [string]), constructs(ExtraKeys);
            /// `(e, key, value)`: that key written through `any`, or added last.
            extra_put => lang_hooks_extra_keys, "extraPut", sig((&mut ExtraKeys, move string, move any) -> void), lowered, constructs(ExtraKeys);
            /// `(key, value)`: the keys of an object that had none its type lacks.
            extra_new => lang_hooks_extra_keys, "extraNew", sig((move string, move any) -> ExtraKeys), lowered, constructs(ExtraKeys);
            /// `(e, have)`: may a spread of the object, which has `have` of its type's keys, keep `e`?
            extra_spreads => lang_hooks_extra_keys, "extraSpreads", sig((&ExtraKeys, u64) -> bool), lowered, constructs(ExtraKeys);
            /// Is it kept by more than one object, so that a write to one copies it first?
            extra_shared => lang_hooks_extra_keys, "extraShared", sig((&ExtraKeys) -> bool), lowered, constructs(ExtraKeys);
            /// That copy.
            extra_copy => lang_hooks_extra_keys, "extraCopy", sig((&ExtraKeys) -> ExtraKeys), lowered, constructs(ExtraKeys);
            /// The keys the object of a spread has, before its parts.
            extra_spread => lang_hooks_extra_keys, "extraSpread", sig(() -> ExtraKeys), lowered, constructs(ExtraKeys);
            /// `(list, from, own)`: the keys of the object made of a view's entries, keys and values
            /// from `list[from]` on, that its type, with the fields `own`, lacks.
            extra_entries => lang_hooks_extra_keys, "extraEntries", sig((&[any], u64, &[string]) -> ExtraKeys), lowered, constructs(ExtraKeys);
            /// `(e, keys)`: the next part of the spread gives these fields of its type.
            extra_placed => lang_hooks_extra_keys, "extraPlaced", sig((&mut ExtraKeys, &[string]) -> void), lowered, constructs(ExtraKeys);
            /// `(e, keys, own, fields, from)`: the next part is an object with the keys `keys`, those
            /// that aren't of its type's fields `own` in `from`; the new object's type's are `fields`.
            extra_taken => lang_hooks_extra_keys, "extraTaken", sig((&mut ExtraKeys, &[string], &[string], &[string], &ExtraKeys) -> void), lowered, constructs(ExtraKeys);
            /// `(r, e, own, have)`: the keys `extra_key_names` gives set in the record `r`, in their
            /// order: those that aren't of the type to their values.
            extra_into => lang_hooks_extra_into, "extraInto", sig((&mut Record(string, any), &ExtraKeys, &[string], &[string]) -> void), lowered, constructs(SpreadRecord);
            /// `(e, before, gone)`: the keys of the only object spread that may have some its type lacks
            /// are the new object's, after its fields `before`, without the keys `gone`.
            extra_after => lang_hooks_extra_keys, "extraAfter", sig((&mut ExtraKeys, move [string], move [string]) -> void), lowered, constructs(ExtraKeys);
            /// `(e, gone, fields, from)`: the next part is the object `from` is made of, without the keys
            /// `gone`; the new object's type's are `fields`.
            extra_whole => lang_hooks_extra_keys, "extraWhole", sig((&mut ExtraKeys, &[string], &[string], &ExtraKeys) -> void), lowered, constructs(ExtraKeys);
            /// `(e, key)`: whether a key taken gives that field of the new type its value.
            extra_claims => lang_hooks_extra_keys, "extraClaims", sig((&ExtraKeys, &string) -> bool), lowered, constructs(ExtraKeys);
            /// `(e, key)`: that value, which is the field's now.
            extra_claim => lang_hooks_extra_keys, "extraClaim", sig((&mut ExtraKeys, move string) -> any), lowered, constructs(ExtraKeys);
            /// `(e, key)`: that key deleted, or an optional one of the type.
            extra_delete => lang_hooks_extra_keys, "extraDelete", sig((&mut ExtraKeys, move string) -> void), lowered, constructs(ExtraKeys);
            /// `(e, key)`: an optional key of the type that was absent is written: listed after those of `e`.
            extra_late => lang_hooks_extra_keys, "extraLate", sig((&mut ExtraKeys, move string) -> void), lowered, constructs(ExtraKeys);
            /// `(e, own, have)`: all the keys of the object, whose type's fields are named `own`
            /// and which has the fields `have`.
            extra_key_names => lang_hooks_extra_keys, "extraKeyNames", sig((&ExtraKeys, &[string], &[string], bool) -> [string]), lowered, constructs(ExtraKeys);
            /// `(buf, x, e, own, accessors, depth)`: the members of the object `x`, which keeps the
            /// keys `e` and whose type's fields are named `own`, as `console.log` shows them: each
            /// of `accessors` as the text after it.
            extra_inspect => lang_hooks_extra_keys, "extraInspect", sig((&mut string, &any, &ExtraKeys, &[string], &[string], u32) -> void), lowered, constructs(ExtraKeys);
            /// `(buf, x, e, own, before, depth)`, of a `Map`, a `Set` or an error in `console.log`: its keys but
            /// for `own`, if there are any, after nothing (`before` is 0), `", "` (1) or `" { "` (2).
            extra_inspect_added => lang_hooks_extra_inspect, "extraInspectAdded", sig((&mut string, &any, &ExtraKeys, &[string], u32, u32) -> void), lowered, constructs(ExtraKeys);
            /// `(n)`: the text of a number used as a key.
            extra_key_text => lang_hooks_extra_keys, "extraKeyText", sig((f64) -> string), lowered, constructs(ExtraKeys);
            // record_shaped.velt: shaped records (#379 records part 1; `velt_vir`
            // `record_shaped.rs`), loaded with the prelude's `Record`.
            /// A shaped record's keys and values, which its field 4 holds (tagged).
            record_shaped => lang_hooks_record_shaped, "RecordShaped", class, lowered;
            /// A record literal of the program's code with a shape (`velt_sema` `record_literal.rs`).
            record_shaped_new => lang_hooks_record_shaped, "recordShapedNew", sig(<A>(u64, move [A]) -> Record(string, A));
            /// A string key read, written and deleted through `any` on a record in a program that can
            /// define properties on records (`velt_vir` `any_record.rs`, `any_set.rs`, `any_delete.rs`).
            record_defines => lang_record_defined_any, "recordDefines", sig(<A>(&Record(string, A)) -> bool), lowered;
            record_defined_get => lang_record_defined_any, "recordDefinedGet", sig(<A>(&Record(string, A), &string) -> any), lowered;
            record_defined_own => lang_record_defined_any, "recordDefinedOwn", sig(<A>(&Record(string, A), &string) -> bool), lowered;
            record_defined_set => lang_record_defined_any, "recordDefinedSet", sig(<A>(&mut Record(string, A), &string, &any) -> void), lowered;
            record_defined_delete => lang_record_defined_any, "recordDefinedDelete", sig(<A>(&mut Record(string, A), &string) -> bool), lowered;
            /// A record frozen through a view of it (`velt_vir` `frozen_mark.rs`, `any_set.rs`, `any_delete.rs`).
            record_freeze => lang_record_frozen, "recordFreeze", sig(<A>(&mut Record(string, A)) -> void), lowered;
            record_is_frozen => lang_record_frozen, "recordIsFrozen", sig(<A>(&Record(string, A)) -> bool), lowered;
            /// Whether a frozen record refuses a write of a key: 1 for one it has, 2 for another, else 0.
            record_frozen_key => lang_record_frozen, "recordFrozenKey", sig(<A>(&Record(string, A), &string) -> u8), lowered;
            /// Whether a key a record held as an `any` lacks is a member it inherits (`velt_vir` `any_record.rs`).
            record_inherits => lang_hooks_record, "recordInherits", sig(<A>(&Record(string, A), &string) -> bool), lowered;
            record_own_get => lang_hooks_record, "recordOwnGet", sig(<A>(&Record(string, A), &string) -> any), lowered;
            /// `KEY in x` of a record held as an `any`, with a well-known symbol (`velt_vir` `any_has.rs`).
            record_symbol_in => lang_record_symbol_in, "recordSymbolIn", sig(<A>(&Record(string, A), symbol) -> bool), lowered;
            /// The value of a symbol key of a record an object is filled from (`velt_vir` `any_record.rs`).
            record_symbol_get => lang_record_symbol_in, "recordSymbolGet", sig(<A>(&Record(string, A), symbol) -> any), lowered;
            /// A shaped record turned into a plain one, before glue reads its map.
            record_unshape => lang_hooks_record_shaped, "recordUnshape", sig(<A, B>(&mut Record(A, B)) -> void), lowered;
            /// The source of a record view (`velt_vir` `record_view.rs`): the object an `any` held.
            record_view_source => lang_hooks_any_record, "RecordViewSource", class, lowered;
            /// The source of a view of the object an `any` holds.
            record_view_new => lang_hooks_any_record, "recordViewNew", sig((move any) -> RecordViewSource), lowered;
            /// A view's record, its mirror empty.
            record_view_make => lang_hooks_any_record, "recordViewMake", sig(<A>(&RecordViewSource) -> Record(string, A)), lowered;
            /// The source's own entry for one key of a view, or `undefined`.
            record_view_get_one => lang_hooks_any_record, "recordViewGetOne", sig((&RecordViewSource, &string) -> any), lowered;
            /// Whether a view's source has one own key.
            record_view_has_one => lang_hooks_any_record, "recordViewHasOne", sig((&RecordViewSource, &string) -> bool), lowered;
            /// Whether a key is `in` a view's source: its own or one it inherits (a class's method).
            record_view_in_one => lang_hooks_any_record, "recordViewInOne", sig((&RecordViewSource, &string) -> bool), lowered;
            /// A value written to a view's source under one key.
            record_view_set_one => lang_hooks_any_record, "recordViewSetOne", sig((&RecordViewSource, &string, move any) -> void), lowered;
            /// The elements of the array, or the values of the object, a view's write is given.
            record_view_items => lang_hooks_any_record, "recordViewItems", sig((&any) -> [any]), lowered;
            /// A key deleted from a view's source (a field of a fixed shape: Node's `TypeError`, #4472).
            record_view_delete_one => lang_hooks_any_record, "recordViewDeleteOne", sig((&mut RecordViewSource, move string) -> void throws TypeError), lowered;
            /// A view's mirror rebuilt from its source before a read of the whole record.
            record_view_sync_all => lang_hooks_any_record, "recordViewSyncAll", sig(<A>(&RecordViewSource) -> Map(string, A)), lowered;
            /// At a conversion to a typed view whose `TypeError` a `catch` takes: each source value
            /// converted once; `undefined`, or the first failure's message (#5294).
            record_view_check => lang_hooks_any_record, "recordViewCheck", sig(<A>(&RecordViewSource) -> any), lowered;
            /// `Object.keys` of a view's source.
            record_view_keys => lang_hooks_any_record, "recordViewKeys", sig((&RecordViewSource) -> [string]), lowered;
            /// The same, and a proxy source's `ownKeys` trap's string and symbol keys.
            record_view_key_list => lang_hooks_any_record, "recordViewKeyList", sig((&RecordViewSource) -> [union(string, symbol)]), lowered;
            record_view_own_keys => lang_hooks_any_record, "recordViewOwnKeys", sig((&any) -> [union(string, symbol)]), lowered;
            record_view_enumerable => lang_hooks_any_record, "recordViewEnumerable", sig((&any) -> bool), lowered;
            /// A value written to a view's source under one key where the source's own write didn't
            /// take it (the `i32`: what that answered). One the source can't hold stops the program
            /// with a `TypeError`.
            record_view_set_rest => lang_hooks_any_record, "recordViewSetRest", sig((&mut RecordViewSource, &string, move any, i32) -> void), lowered;
            /// The same in a function that throws the `TypeError`.
            record_view_set_rest_or_throw => lang_hooks_any_record, "recordViewSetRestOrThrow", sig((&mut RecordViewSource, &string, move any, i32) -> void throws TypeError), lowered;
            /// `record_view_delete_one` in a function that throws the `TypeError`.
            record_view_delete_one_or_throw => lang_hooks_any_record, "recordViewDeleteOneOrThrow", sig((&mut RecordViewSource, move string) -> void throws TypeError), lowered;
            /// `delete r[k]` and `Object.assign(r, other)` where a `catch` takes the `TypeError` of a
            /// view's source (`velt_vir` `record_routed.rs`).
            record_delete_caught => lang_hooks_any_record, "recordDeleteCaught", sig(<A>(&mut Record(string, A), &string) -> bool throws TypeError), lowered;
            /// `r[k] = v` of a plain record there, in a program that may freeze one through a view of it.
            record_set_caught => lang_hooks_any_record, "recordSetCaught", sig(<A>(&mut Record(string, A), move string, move A) -> void throws TypeError), lowered;
            record_extend_caught => lang_hooks_any_record, "recordExtendCaught", sig(<A>(&mut Record(string, A), &Record(string, A)) -> void throws TypeError), lowered;

            // any_ops.velt: operators on `any` values holding objects (`ToPrimitive` first).
            /// `ToPrimitive(v, hint)` of an `any` holding an object or a function.
            any_primitive => lang_hooks_any_ops, "anyPrimitive", sig((&any, &string, &string) -> any throws TypeError), lowered;
            /// `ToPropertyKey(k)` of an `any` that holds no string (velt_sema `in_any_key.rs`).
            any_property_key => lang_hooks_any_ops, "anyPropertyKey", sig((move any, &string) -> any throws TypeError), lowered;
            /// `ToPrimitive(v, hint)` of an object no class method of the program answers (`any_prim.rs`).
            any_primitive_plain => lang_hooks_any_ops, "anyPrimitivePlain", sig((move any, &string, &string) -> any throws TypeError), lowered;
            /// What a `valueOf()`, `toString()` or `[Symbol.toPrimitive]` returned, checked a primitive.
            any_prim_keep => lang_hooks_any_ops, "anyPrimKeep", sig((move any, &string) -> any throws TypeError), lowered;
            /// `ToNumber` of an object an `any` holds, for `-`, `*`, `<`, `+x` (`dynamic_arith.rs`).
            any_object_number => lang_hooks_any_ops, "anyObjectNumber", sig((&any, &string) -> f64 throws TypeError);
            /// `anyObjectNumber` of one operand of a binary `-`, `*`, `/`, ... beside the other, which tells a bigint's two errors apart (`dynamic_arith.rs`).
            any_operand_number => lang_hooks_any_ops, "anyOperandNumber", sig((&any, &any, &string) -> f64 throws TypeError);
            /// `Number(v)` of an object or a bigint an `any` holds: `anyObjectNumber`, a bigint converted (`conversions.rs`).
            any_number_of => lang_hooks_any_ops, "anyNumberOf", sig((&any, &string) -> f64 throws TypeError);
            /// The `any` operand of an arithmetic operator whose other operand is a bigint, checked to hold one (`ops.rs`).
            any_big_operand => lang_hooks_any_ops, "anyBigOperand", sig((move any) -> any);
            /// `a + b` of dynamic values one of which holds a string or an object (`dynamic_arith.rs`).
            any_add => lang_hooks_any_ops, "anyAdd", sig((move any, move any, &string) -> any throws TypeError);
            /// `<`, `>`, `<=`, `>=` of dynamic values one of which holds an object (`dynamic_relational.rs`).
            any_relational => lang_hooks_any_ops, "anyRelational", sig((move any, move any, i64, &string) -> bool throws TypeError);
            /// `a == b` of an object and a primitive (`velt_vir` `any_eq.rs`).
            any_loose_eq => lang_hooks_any_ops, "anyLooseEq", sig((&any, &any, &string) -> bool throws TypeError), lowered;

            // class_object.velt: classes as values, and `x.constructor` of an `any`.
            /// The rest element type of a class object's function type, read by `velt_vir` `glue/format.rs`.
            class_marker => lang_hooks_class_object, "ClassMarker", class, lowered;
            /// A class used as a value (`velt_sema` `ctor_objects.rs`; printed by `glue/format.rs`).
            class_object => lang_hooks_class_object, "classObject", sig((&string, &string, &string) -> FnRest(([ClassMarker(string)]) -> any)), lowered;
            /// `class_object` of a class with static fields or accessors.
            class_object_statics => lang_hooks_class_object, "classObjectStatics", sig((&string, &string, &string, move any) -> FnRest(([ClassMarker(bool)]) -> any)), lowered;
            // class_statics.velt: loaded with the first class with static members used as a value.
            /// `class_object` of a class whose static members are methods, or its base class's.
            class_object_methods => lang_hooks_class_statics, "classObjectMethods", sig((&string, &string, &string, move any) -> FnRest(([ClassMarker([string])]) -> any)), lowered;
            /// A static member of a class held as `any` (`velt_vir` `class_statics.rs`).
            class_static => lang_hooks_class_statics, "classStatic", sig((&any, move string) -> any), lowered;
            /// Whether a class held as `any` has a static member.
            class_static_has => lang_hooks_class_statics, "classStaticHas", sig((&any, move string) -> bool), lowered;
            /// A write of a static field through `any`: whether it is one.
            class_static_set => lang_hooks_class_statics, "classStaticSet", sig((&any, move string, move any) -> bool), lowered;
            /// The names of the static fields of a class held as `any`.
            class_static_names => lang_hooks_class_statics, "classStaticNames", sig((&any) -> [string]), lowered;
            /// The keys `for…in` of an `any` visits, where a class has static fields of a base
            /// class (`velt_sema` `for_in_class.rs`).
            class_for_in_keys => lang_hooks_class_statics, "classForInKeys", sig((&any) -> [string]);
            /// A static member was written (`velt_sema` `class_statics.rs`).
            class_static_written => lang_hooks_class_statics, "classStaticWritten", sig((&any) -> any);
            /// A static member `any` can't give yet (`velt_sema` `class_statics.rs`).
            class_static_refused => lang_hooks_class_statics, "classStaticRefused", sig((&string) -> any);
            // class_object.velt again.
            /// A call of a class object through `any`: Node's `TypeError` (`velt_vir` `any_not_fn.rs`).
            class_call_error => lang_hooks_class_object, "classCallError", sig((&any) -> void throws TypeError), lowered;
            /// Node's `TypeError` naming a key known at run time, thrown (`velt_vir` `any_not_fn.rs`).
            key_type_error => lang_hooks_class_object, "keyTypeError", sig((&string, &string, &string) -> any throws TypeError), lowered;
            /// Node's `TypeError` of a message known when the program is compiled, thrown (`velt_vir` `any_not_fn.rs`).
            text_type_error => lang_hooks_class_object, "textTypeError", sig((move string) -> any throws TypeError), lowered;
            /// Node's `TypeError` of `key in v` where `v` is no object, thrown (`velt_vir` `any_proto_key.rs`).
            in_type_error => lang_hooks_class_object, "inTypeError", sig((&string, &any) -> any throws TypeError), lowered;
            /// `v.constructor` of an `any` holding no class instance (`velt_sema` `ctor_objects.rs`).
            any_ctor => lang_hooks_class_object, "anyCtor", sig((&any, move any, move any, move any, move any, move any, move any, move any) -> any);
            /// `r.constructor` of an `any` holding a record.
            any_record_ctor => lang_hooks_class_object, "anyRecordCtor", sig((move any, move any) -> any);
            /// `v.constructor` of an `any` without an own `constructor`: sema writes the class dispatch.
            any_constructor => lang_hooks_class_object, "anyConstructor", sig((&any) -> any);
            /// `new f(args)` of an `any` `f`: Node's `TypeError` for no constructor (`velt_sema` `ctor_values.rs`).
            any_new => lang_hooks_class_object, "anyNew", sig((&any, &string) -> any throws TypeError);
            /// `new f(args)` of an `any` holding a class it can't construct with those arguments.
            any_new_class => lang_hooks_class_object, "anyNewClass", sig((&string) -> any throws TypeError);
            /// `v.constructor` of an instance of a class declared in a function.
            any_ctor_local => lang_hooks_class_object, "anyCtorLocal", sig((&string) -> any);
            /// `v.constructor` of an instance of a std class JavaScript doesn't name: an error.
            any_ctor_unsupported => lang_hooks_class_object, "anyCtorUnsupported", sig((&string) -> any);
            // never_args.velt: loaded with a function that declares a `never` parameter it uses.
            /// The argument a call through `any` kept for a `never` parameter (`velt_sema` `never_params.rs`, `velt_vir` `never_args.rs`).
            never_arg => lang_hooks_never_args, "neverArg", sig(() -> any), lowered;
            /// Keeps an argument for a `never` parameter (`velt_vir` `never_args.rs`, `velt_sema` `never_params.rs`).
            never_pass => lang_hooks_never_args, "neverPass", sig((move any, bool) -> void), lowered;
            // json_fault.velt: loaded with `JSON.stringify`.
            /// What the program's code called by `JSON.stringify` threw, kept (`velt_vir` `any_threw.rs`).
            json_threw => lang_hooks_json_fault, "jsonThrew", sig((move Error) -> void), lowered;
            /// The text of `JSON.stringify(value, replacer)`, or what was kept thrown (`velt_sema` `json_layout.rs`).
            json_checked => lang_hooks_json_fault, "jsonChecked", sig((move string) -> string throws Error);
            /// `JSON.stringify` throws what was kept (text_faults.rs).
            json_throw => lang_hooks_json_fault, "jsonThrow", sig(() -> never throws Error);
            // any_sym.velt: a symbol constant key of an `any` in a program without `Proxy` (#5353): a
            // record's own table of symbol keys, else the member the symbol names.
            /// `o[KEY]` (`dynamic_member.rs`, `dynamic_write.rs`).
            any_get_sym_plain => lang_hooks_any_sym, "anyGetSymPlain", sig((&any, &string, symbol) -> any);
            /// `o[KEY] = v` (`dynamic_write.rs`).
            any_set_sym_plain => lang_hooks_any_sym, "anySetSymPlain", sig((&any, &string, symbol, move any) -> void);
            /// `KEY in o` (`velt_sema` `dynamic_in.rs`).
            any_has_sym_plain => lang_hooks_any_sym, "anyHasSymPlain", sig((&any, &string, symbol) -> bool);
            /// `delete o[KEY]`, strict code, in a program that defines no properties (`dynamic_delete.rs`).
            any_set_sym_fault => lang_hooks_any_sym, "anySetSymFault", sig((&any, &string, symbol, move any) -> void throws TypeError);
            any_delete_sym_fault => lang_hooks_any_sym, "anyDeleteSymFault", sig((&any, move string, symbol) -> bool throws TypeError);
            /// `delete o[KEY]`, strict code, in a program that defines properties (`dynamic_delete.rs`).
            any_delete_sym_checked => lang_hooks_any_sym, "anyDeleteSymChecked", sig((&any, move string, symbol) -> string throws TypeError);
        }
    };
}
