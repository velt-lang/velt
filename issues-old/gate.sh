#!/bin/bash
# gate.sh <branch>: build and clippy of the merged tree with the branch in it
cd /home/user/w/all; git -c user.name=x -c user.email=x@x merge -q --no-edit $1 2>&1 | grep -iE 'conflict'
export CARGO_TARGET_DIR=/home/user/w/target2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
cargo build --workspace 2>&1 | grep -vE '^ +Compiling' | tail -20; echo built
cargo clippy -p velt_sema -p velt_vir --all-targets -- -D warnings 2>&1 | grep -E '^(error|warning)' -A12 | head -60; echo clippied
