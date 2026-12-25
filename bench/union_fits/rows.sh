#!/bin/bash
# Instruction counts (cachegrind) of base vs head for a union value asserted to a member that
# another member's values fit (#5341): programs that hold both members and assert each where it
# is held, which are right without the arms for the other member, so they must not pay for them;
# and one (unmade.velt) that never makes a value of the other member.
#
# usage: GIT_DIR=<repo> WORK=<dir> bench/union_fits/rows.sh <base-ref> <head-ref>
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bash "$here/../program_instr.sh" "$1" "$2" \
  bench/union_fits/array.velt \
  bench/union_fits/record.velt \
  bench/union_fits/iterables.velt \
  bench/union_fits/toset.velt \
  bench/union_fits/unmade.velt
