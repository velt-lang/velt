//! The string methods' rows of the hook table (std/lang/string/, #2198), and a byte range as a
//! string, the command-line arguments and a number stored into an integer array (#2196, #3182):
//! the searches, `trim`, `repeat`, `padStart` / `padEnd`, `split`, `replace` / `replaceAll` and
//! the case mapping, which the prelude's methods call by role (`hookCall`), so a program loads a
//! method's module only when live code calls it; `replace` with a function, which sema calls; and
//! `Date`'s zone name, a string the prelude's `toTimeString` gets by role the same way. Those that
//! take and return only strings and numbers are `prebuilt`. Kept apart from the rest of the table
//! ([`super`]), which [`with_string_hooks`] gives to `with_inspect_layout_hooks!` with these rows
//! after it.

/// `with_inspect_layout_hooks!` over the rows given, then the string methods'.
macro_rules! with_string_hooks {
    ($($rows:tt)*) => {
        with_inspect_layout_hooks! {
            $($rows)*
            // velt/lang/string/search: the string searches (#2198), which the prelude's methods call by
            // role (`hookCall`), so a program loads them only when live code calls one.
            /// `s.indexOf(needle, from)`.
            string_index_of => lang_string_search, "indexOf", sig((&string, &string, i64) -> i64);
            /// `s.lastIndexOf(needle, from)`.
            string_last_index_of => lang_string_search, "lastIndexOf", sig((&string, &string, i64) -> i64);
            /// `s.includes(needle, position)`.
            string_includes => lang_string_search, "includes", sig((&string, &string, i64) -> bool);
            /// `s.startsWith(prefix)`.
            string_starts_with => lang_string_search, "startsWith", sig((&string, &string) -> bool);
            /// `s.endsWith(suffix)`.
            string_ends_with => lang_string_search, "endsWith", sig((&string, &string) -> bool);
            /// `s.replace(from, (match, offset, string) => …)` with a string pattern (`velt_sema`
            /// `regex_args.rs`): a function taking fewer of JavaScript's arguments converts as any
            /// function value does.
            replace_string_calling => lang_hooks_string, "replaceCalling",
                sig(<A>(&mut string, &mut string, &Fn((string, f64, string) -> string throws A)) -> string throws A);
            /// `s.replaceAll(from, (match, offset, string) => …)` with a string pattern.
            replace_all_string_calling => lang_hooks_string, "replaceAllCalling",
                sig(<A>(&mut string, &mut string, &Fn((string, f64, string) -> string throws A)) -> string throws A);
            /// `String(b)`, `${b}`, `b.toString()` and `"a" + b` of a boolean: the literal `"true"`
            /// or `"false"` (static, nothing allocated), which lowering calls (`stringify.rs`).
            bool_text => lang_hooks_string, "boolText", sig((bool) -> string), lowered,
                bench("string_join");

            // velt/lang/string/trim and fill: the methods that return part of a string or build one
            // (#2198), called by role as the searches are.
            /// `s.trim()`.
            string_trim => lang_string_trim, "trim", sig((&string) -> string),
                bench("string_methods"), prebuilt;
            /// `s.trimStart()`.
            string_trim_start => lang_string_trim, "trimStart", sig((&string) -> string),
                bench("string_methods"), prebuilt;
            /// `s.trimEnd()`.
            string_trim_end => lang_string_trim, "trimEnd", sig((&string) -> string),
                bench("string_methods"), prebuilt;
            /// `parts.join(sep)` of the `count` strings at `parts` (the elements of an array of
            /// strings, which the prelude's `join` passes by their address: an array does not
            /// cross into a prebuilt object), at least two.
            string_join => lang_string_join, "joinAt", sig((usize, usize, &string) -> string),
                bench("string_join"), prebuilt;
            /// `s.split(sep, limit)` with a string separator; `limit` after JavaScript's `ToUint32`.
            string_split => lang_string_split, "split", sig((&string, &string, u32) -> [string]),
                bench("string_methods");
            /// `s.replace(from, to)` with a string pattern.
            string_replace => lang_string_replace, "replace", sig((&string, &string, &string) -> string),
                bench("string_methods"), prebuilt;
            /// `s.replaceAll(from, to)` with a string pattern.
            string_replace_all => lang_string_replace, "replaceAll",
                sig((&string, &string, &string) -> string),
                bench("string_methods"), prebuilt;
            /// `s.toUpperCase()`: full Unicode default case mapping.
            string_to_upper => lang_string_case, "toUpperCase", sig((&string) -> string),
                bench("string_methods"), prebuilt;
            /// `s.toLowerCase()`, as `string_to_upper`.
            string_to_lower => lang_string_case, "toLowerCase", sig((&string) -> string),
                bench("string_methods"), prebuilt;

            // The rare paths of the string code above, each behind a call as they are out of line
            // anyway: a program compiles the short paths around them and calls these in their
            // objects. Prebuilt, and used by the prebuilt methods as well, whose objects hold them.
            /// `byteSlice` (velt/lang/string/byte_slice) of more than 22 bytes.
            string_long_piece => lang_string_long_piece, "longPiece",
                sig((&string, u64, u64, u64) -> string), bench("string_methods"), prebuilt;
            /// `byteSlice` of at most 22 bytes of a string that isn't ASCII.
            string_wide_piece => lang_string_long_piece, "inlinedWide",
                sig((&string, u64, u64, u64) -> string), bench("string_methods"), prebuilt;
            /// The first match of a long needle whose candidates keep failing late (needle_scan.velt).
            string_two_way => lang_string_two_way, "findTwoWay",
                sig((&string, &string, usize, usize, usize, usize, u64) -> i64), prebuilt;
            /// The last such match.
            string_two_way_last => lang_string_two_way, "rfindTwoWay",
                sig((&string, &string, usize, usize, usize, u64) -> i64), prebuilt;
            /// `split`'s search for a separator that can match half of a surrogate pair.
            string_half_find => lang_string_half_pos, "halfFindPos",
                sig((&string, &string, u64) -> u64), prebuilt;
            /// The position after such a match.
            string_units_after => lang_string_half_pos, "unitsAfter",
                sig((&string, u64, &string, usize) -> u64), prebuilt;
            /// The text between two such positions.
            string_units_text => lang_string_half_pos, "unitsText",
                sig((&string, u64, u64) -> string), prebuilt;
            /// The text of one code unit at such a position.
            string_unit_text => lang_string_half_pos, "unitText", sig((&string, u64) -> string),
                prebuilt;

            // velt/text/regex/engine: the engine of regular expressions, behind the address of a block
            // that holds a compiled pattern, which `RegExp` calls by role. Lists of positions come back
            // as the address of a block of words (std/text/regex/words.velt).
            /// The block of a pattern with these flags, 0 for one that is wrong.
            regex_open => text_regex_engine, "regexOpen", sig((&string, &string) -> u64), prebuilt;
            /// What is wrong with a pattern `regex_open` refused.
            regex_fault => text_regex_engine, "regexFault", sig((&string, &string) -> string), prebuilt;
            /// A block of the same pattern, for a copy of its regex.
            regex_copy => text_regex_engine, "regexCopy", sig((u64) -> u64), prebuilt;
            /// Frees a block.
            regex_close => text_regex_engine, "regexClose", sig((u64) -> void), prebuilt;
            /// The name of one of its groups, empty for one without.
            regex_name => text_regex_engine, "regexName", sig((u64, u64) -> string), prebuilt;
            /// A pattern as a regex literal's body.
            regex_source => text_regex_engine, "regexSource", sig((&string) -> string), prebuilt;
            /// Flags in JavaScript's order.
            regex_flags => text_regex_engine, "regexFlags", sig((&string) -> string), prebuilt;
            /// A bit for each flag (std/text/regex/flag_words.velt), all bits for wrong flags.
            regex_flag_bits => text_regex_engine, "regexFlagBits", sig((&string) -> u64), prebuilt;
            /// A text with what means something in a pattern escaped.
            regex_escape => text_regex_engine, "regexEscape", sig((&string) -> string), prebuilt;
            /// The parts of the text a match is replaced by, as places in it.
            regex_places => text_regex_engine, "regexPlaces", sig((&string, u64, bool) -> u64), prebuilt;
            /// The code unit of a byte of a string.
            regex_unit => text_regex_engine, "regexUnit", sig((&string, u64) -> u64), prebuilt;
            /// The text of a string between two of its bytes.
            regex_text => text_regex_engine, "regexText", sig((&string, u64, u64) -> string), prebuilt;
            /// The text of a string between two of its code units.
            regex_slice => text_regex_engine, "regexSlice", sig((&string, u64, u64) -> string), prebuilt;
            /// The code unit a search goes on from after an empty match.
            regex_past => text_regex_engine, "regexPast", sig((&string, u64, bool) -> u64), prebuilt;
            /// Whether a string has a match at or after a position, or, `sticky`, at it.
            regex_test => text_regex_engine, "regexTest", sig((u64, &string, u64, bool) -> bool), prebuilt;
            /// The first such match's slots.
            regex_exec => text_regex_engine, "regexExec", sig((u64, &string, u64, bool) -> u64), prebuilt;
            /// Every match's slots, with or without the groups'.
            regex_all => text_regex_engine, "regexAll", sig((u64, &string, bool) -> u64), prebuilt;
            /// The string with its first or every match replaced by a text.
            regex_replace => text_regex_engine, "regexReplace",
                sig((u64, &string, &string, bool) -> string), prebuilt;
            /// Where the pieces between the matches are, at most so many.
            regex_split => text_regex_engine, "regexSplit", sig((u64, &string, u64) -> u64), prebuilt;

            // velt/lang/string/positions: a code unit of a string that is not ASCII, which lowering
            // calls past `strCharCodeAt`'s inline ASCII read (#2816). Prebuilt: the translation's
            // cache is `ThreadLocal`s the program shares (`prebuilt::thread_shared`), and the
            // object imports the program's `STR_EPOCH`.
            /// `s.charCodeAt(i)` of a string that is not ASCII: the code unit, or -1 out of range.
            string_char_code_at => lang_string_positions, "charCodeAtWide", sig((&string, i64) -> i64),
                lowered, constructs(CharCode), bench("string_methods"), prebuilt;
            /// `s.charCodeAt(i)` stepping from the unit `at` read at position `p` before:
            /// `unit << 32 | position`, or all ones out of range. velt_opt's `char_cursor` calls it
            /// in place of `string_char_code_at` in a loop, which keeps `at` and `p` (#4099).
            string_char_code_at_from => lang_string_positions, "charCodeAtFrom",
                sig((&string, i64, i64, u64) -> u64), lowered, constructs(CharCode),
                bench("string_methods"), prebuilt;
            /// `s.slice(start, end)` of a string that is not ASCII (the prelude's `sliceOf` and
            /// `charAt` past their inline ASCII paths; `substring` and `at` through them).
            string_slice => lang_string_positions, "sliceWide", sig((&string, i64, i64) -> string),
                bench("string_methods"), prebuilt;

            // velt/lang/hooks/str_core: a string's copy and drop (#2196 track K S4), which lowering
            // calls for every copy and drop of a heap string, so they load with the prelude and
            // are called prebuilt. `@noInline`: velt_opt knows them by name (`str_hooks`), and
            // velt_codegen_llvm `strings.rs` tests a drop's form inline before the call.
            /// A copy of a string: one more reference to its buffer when it has one.
            str_clone => lang_hooks_str_core, "strClone", sig((&string) -> string), lowered,
                bench("string_methods"), prebuilt;
            /// Gives up a heap string's reference to its buffer; the caller zeroes the string.
            str_drop => lang_hooks_str_core, "strDrop", sig((&string) -> void), lowered,
                bench("string_methods"), prebuilt;
            /// `s += t` in place (S4 step 2): `s`'s buffer when it holds the only reference and has
            /// room or can grow, else a new string; `t` may be `s` or lie in its buffer.
            str_append => lang_hooks_str_core, "strAppend", sig((&mut string, &string) -> void),
                lowered, bench("string_methods"), prebuilt;
            /// `a + b` as one new string of its size (an empty operand: the other one, shared).
            str_concat => lang_hooks_str_core, "strConcat", sig((&string, &string) -> string),
                lowered, bench("string_methods"), prebuilt;
            // The builder (S4 step 3, std/lang/string/builder.velt): template literals, chains of
            // `+` and the glue of printing and `JSON.stringify` build into a string in place; a
            // piece that is a string is `str_append`, a drop is `str_drop`.
            /// A new builder with room for the hint: inline up to 23 bytes, else a heap buffer.
            strbuf_new => lang_hooks_str_core, "strbufNew", sig((u64) -> string), lowered,
                bench("string_methods"), prebuilt;
            /// A template's longest part as its builder, `head` in front, when its buffer is the
            /// part's alone (rt_abi_async.md §12.1): written to the last argument, true.
            strbuf_adopt => lang_hooks_str_core, "strbufAdopt",
                sig((&mut string, &string, u64, &mut string) -> bool), lowered,
                bench("string_methods"), prebuilt;
            /// The built string, moved out (a short one made inline); the builder is left empty.
            strbuf_finish => lang_hooks_str_core, "strbufFinish", sig((&mut string) -> string),
                lowered, bench("string_methods"), prebuilt;
            /// Literal text appended: its address, and its byte count with its units above (ASCII
            /// when the two agree; other text is counted).
            str_push_text => lang_hooks_str_core, "strPushText",
                sig((&mut string, u64, u64) -> void), lowered, bench("string_methods"), prebuilt;
            /// Up to 24 bytes of ASCII held in three words appended (`strbufPushAsciiWords`' slow
            /// path).
            str_push_words => lang_hooks_str_core, "strPushWords",
                sig((&mut string, u64, u64, u64, u64) -> void), lowered,
                bench("string_methods"), prebuilt;
            /// One byte appended (generated glue's punctuation).
            str_push_byte => lang_hooks_str_core, "strPushByte", sig((&mut string, u8) -> void),
                lowered, bench("string_methods"), prebuilt;

            // velt/lang/hooks/str_key: a string's `==` and its hash as a `Map`/`Set` key (#2196),
            // which lowering calls for every string comparison and key, so they load with the
            // prelude. `@noInline`: velt_opt's `map_probe` knows them by name, and
            // velt_codegen_llvm `strings.rs` writes their common cases inline in their place.
            /// `a == b` on strings: the same UTF-8 bytes.
            str_equals => lang_hooks_str_key, "strEquals", sig((&string, &string) -> bool), lowered,
                bench("string_methods");
            /// The hash a string key is stored under (`Map`, `Set`, `Record` keys).
            str_hash => lang_hooks_str_key, "strHash", sig((&string) -> u64), lowered,
                bench("map_get_utf8");
            /// The hash by which a map with a secret of its own places a string key.
            str_hash_by_secret => lang_hooks_str_key, "strHashBySecret",
                sig((&string, u64) -> u64), lowered, bench("map_get_utf8");

            /// Which of a table's names a key is, for the members of a value held as `any`.
            str_among => lang_hooks_str_key, "strAmong",
                sig((&string, usize, usize) -> u64), lowered, bench("string_methods");

            // velt/lang/hooks/str_order: the order of strings (#2196), which lowering calls for a
            // comparison (`StrOrder`) and the prelude's `compareTo` by role.
            /// `a < b` and the other orderings of strings, `compareTo`: -1, 0 or 1 in UTF-16
            /// code-unit order.
            str_compare => lang_hooks_str_order, "strCompare", sig((&string, &string) -> i32),
                lowered, constructs(StrOrder), bench("string_order"),
                prebuilt;

            // velt/lang/bytes/range_text: a byte range as a string (#2196), which the prelude's
            // `utf8Slice` calls by role, so a program loads the decoder only when live code calls it.
            /// `b.utf8Slice(start, end)` with its positions clamped (`from <= to <= b.length`).
            bytes_range_text => lang_bytes_range_text, "rangeText", sig((&[u8], usize, usize) -> string),
                bench("bytes_utf8");

            // velt/lang/hooks/process_argv: the command-line arguments (#2196), which `argList`
            // (`process.argv`, velt/process's `argv`) reads by role, one at a time, so a program
            // loads the readers only when live code reads them, and calls their prebuilt object
            // where the build cache holds it.
            /// The number of arguments: of `process.argv`'s `[runtime, script, ...args]` (1), else
            /// of `argv()`'s list (0).
            process_arg_count => lang_hooks_process_argv, "argCount", sig((u32) -> u64), prebuilt;
            /// Argument `i` of the list `process_arg_count` counts; "" past the last.
            process_arg_at => lang_hooks_process_argv, "argAt", sig((u32, u64) -> string), prebuilt;
            /// Around a change of the environment by std (`step`; not under a JS host): before a
            /// change of any other variable no first read of the arguments runs (0) until after
            /// it (1); before a change of one of velt's two variables (4, with bit 1 for
            /// `VELT_ARGV` set, 2 for `VELT_SCRIPT`) their values, the strings, kept for the
            /// first read, which takes them in place of the environment's. None reads them.
            process_args_change => lang_hooks_process_argv, "argsChange",
                sig((u32, &string, &string) -> void), prebuilt;

            // velt/lang/hooks/int_store: a `number` stored into an element of an integer array,
            // converted as a typed array stores it (#3182; `velt_sema` `element_store.rs` calls
            // them, and only a program with such a store loads the module).
            /// `buf[i] = n` on a `u8[]` (ToUint8).
            number_to_u8 => lang_hooks_int_store, "toUint8", sig((f64) -> u8);
            /// `xs[i] = n` on an `i8[]` (ToInt8).
            number_to_i8 => lang_hooks_int_store, "toInt8", sig((f64) -> i8);
            /// `xs[i] = n` on a `u16[]` (ToUint16).
            number_to_u16 => lang_hooks_int_store, "toUint16", sig((f64) -> u16);
            /// `xs[i] = n` on an `i16[]` (ToInt16).
            number_to_i16 => lang_hooks_int_store, "toInt16", sig((f64) -> i16);
            /// `xs[i] = n` on a `u32[]` (ToUint32).
            number_to_u32 => lang_hooks_int_store, "toUint32", sig((f64) -> u32);
            /// `xs[i] = n` on an `i32[]` (ToInt32).
            number_to_i32 => lang_hooks_int_store, "toInt32", sig((f64) -> i32);
            /// `s.repeat(count)` of a count the prelude's method has checked.
            string_repeat => lang_string_fill, "repeat", sig((&string, i64) -> string),
                bench("string_methods"), prebuilt;
            /// `s.padStart(target, fill)`.
            string_pad_start => lang_string_fill, "padStart", sig((&string, i64, &string) -> string),
                bench("string_methods"), prebuilt;
            /// `s.padEnd(target, fill)`.
            string_pad_end => lang_string_fill, "padEnd", sig((&string, i64, &string) -> string),
                bench("string_methods"), prebuilt;

            // velt/lang/hooks/date_zone_name: the zone name `Date`'s `toString()` and
            // `toTimeString()` end with (#3152), called by role, so a program loads the table of
            // names only when live code calls one.
            /// The local zone's long name at `(t, offset)`, ms since the epoch and the offset there
            /// in seconds, as Node prints it.
            date_zone_name => lang_hooks_date_zone_name, "dateZoneName", sig((f64, i64) -> string);
        }
    };
}
