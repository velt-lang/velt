Goldens by the unit with the walk check, on 3ccc220c51 (a compiler with debug assertions).

    VELT_UNITS=2 VELT_UNITS_MAKE=1 VELT_UNITS_DISK=<dir> velt check <any program that uses a promise>
    VELT_UNITS=2 VELT_UNITS_SAY=1 VELT_UNITS_DISK=<dir> VELT_UNITS_WALK_CHECK=1 \
      python3 bench/units_walk/goldens.py <velt> <checkout> <file with a golden's path per line>

Only goldens with a `.out` are run. Not covered: `lang/errors` (971 files, 946 with a `.err`).

Refused by the unit, right whole: std/closure_beside_rest_branch.

Stops of the check, output right without it (all in tests/golden/lang):
- before a walk went on for a changed fact too:
  any_member_union_types, never_made_proxy: more than the build took away, a listener's options type
  format_slot_throws_bound, generated_functions_access, generated_functions_rewritten,
  generated_readonly_built: std/lang/hooks/thrown
- since then: brand_nested, unique_symbol_checked: more than the build took away (inspect_layout,
  views); guard_callbacks: more than a walk from the roots (generated JSON writers)

Refused by design (`get message()` on a class extending Error): any_call_glue_reach,
any_call_kept_message, error_message_getter, error_message_getter_inspect,
error_message_getter_uncaught, proxy_text_closure_caught, uncaught_getter_changes_error.

The answer kept lacks code (`check_kept`), so a fact the walk asks for is still not among
`live_facts::Facts`: std/workers_hooks/hook_not_called, std/workers_hooks/hook_not_reached. They lack
`hooks::emitter`, std's views (std/lang/hooks/views) and maps, and one construct (0x100000). Output
right without the check.

Known on every head: std/fetch_abort_custom_reason (#3005). Refused by design too: std/uncaught_one_report.
