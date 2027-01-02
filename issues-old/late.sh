#!/bin/bash
# late.sh: after a build of the merged tree: merges the tests, runs all lists and new goldens
cd /home/user/w/all
export TG=/home/user/w/target2 ST=/home/user/w/all/std VH=/home/user/w/vh2
for g in lang/import_type_spread_const lang/const_given_in_initializer lang/const_tuple_given std/json_parse_generic_arrow lang/indexed_type_compared_with_union lang/method_value_default lang/promise_of_promise_written lang/iface_generic_target lang/iface_generic_target_proxy lang/const_given_under_lock_warned lang/generic_fn_value_initializers; do /home/user/iss/r.sh tests/golden/$g.velt x 60 > /tmp/o; if diff /tmp/o tests/golden/$g.out > /tmp/d; then echo "$g ok"; else echo "$g DIFF"; head -12 /tmp/d; fi; done
cd /home/user/iss; cat fz.list f22.list fall.list > fy.list; /home/user/w/t.sh fy.list 420
