# e.sh <060|trial> cmd...: runs with that toolchain's environment
c=$1; shift; D=$B/meas; S=$S
export VELT_BUILD_CACHE=$D/cache-$c VELT_HOME=$D/home-$c VELT_NATIVE_FROM_SOURCE=1 VELT_ZIG=$S/home/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
[ $c != 060 ] && export VELT_CLI=$D/pk/$c/bin/velt
case $c in 060) V=$S/v060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt; cd $B/t060;; *) V=$D/pk/$c/bin/veltc; export VELT_UNITS=${UNITS:-auto} VELT_COMPILER=$D/pk/$c/bin/veltc; case $c in map*) cd $B/early;; list*) cd $B/listing;; *) cd $B/walk;; esac;; esac
exec "${PRE[@]}" $V "$@"
