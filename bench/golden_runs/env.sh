cfg() {
tree=$1; T=/home/user/velt-build/$tree; C=$T/cfg/$2${GEN:-}
mkdir -p $C/cache $C/home $C/tmp
unset VELT_COMMON_ERRORS VELT_CAN_THROW
case $2 in default) ;; rule) export VELT_COMMON_ERRORS=rule,types;; rule0) export VELT_COMMON_ERRORS=rule,types VELT_CAN_THROW=0;; *) exit 9;; esac
export VELT_BUILD_CACHE=$C/cache VELT_HOME=$C/home TMPDIR=$C/tmp
export VELT_ZIG=$HOME/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
export CARGO_MANIFEST_DIR=/home/user/branches/$tree/crates/veltc
export LC_ALL=C.UTF-8
}
