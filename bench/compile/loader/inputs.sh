#!/usr/bin/env bash
# Run in a fresh directory, with S the source and loader-main, loader-copy and
# loader-trial populated as in README.md.
set -eu
D=$PWD
export VELT_NATIVE_FROM_SOURCE=1 VELT_BUILD_STAMP=off VELT_CACHE_WARM=off
mkdir -p new/small new/two new/three
git -C "$S" archive HEAD examples/{package.velt,http_hello.velt} packages/http-server bench/chat/velt | tar -xf - -C new
python3 "$S/bench/compile/scale/app.py" 20000 new/service20
python3 "$S/bench/compile/scale/app.py" 100000 new/service99
python3 "$S/bench/compile/scale/gen.py" 100000 new/classes
printf '%s\n' 'console.log("Hello, world!");' > new/small/hello.velt
printf '%s\n' 'import { sum } from "./sum";' 'console.log(sum(1,2));' > new/two/main.velt
printf '%s\n' 'export function sum(a: number, b: number): number { return a + b; }' > new/two/sum.velt
cp new/two/main.velt new/three/main.velt
printf '%s\n' 'import { add } from "./add";' 'export function sum(a: number, b: number): number { return add(a,b); }' > new/three/sum.velt
printf '%s\n' 'export function add(a: number, b: number): number { return a + b; }' > new/three/add.velt
for arm in main copy trial; do
    export VELT_HOME="$D/home-$arm" VELT_STD="$D/loader-$arm/std" VELT_CLI="$D/loader-$arm/bin/velt"
    mkdir "$VELT_HOME"
    cp -a new "$VELT_HOME/"
    (cd "$VELT_HOME/new/bench/chat/velt" && "$VELT_CLI" install)
    (cd "$VELT_HOME/new/examples" && "$VELT_CLI" install)
done
