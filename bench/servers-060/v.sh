# v.sh <args>: the debug velt of the branch
export HOME=${VH:-/root/r/vh} VELT_STD=${VS:-/root/velt-branches/rec/std} VELT_ZIG=/root/r/zig/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig GIT_CONFIG_GLOBAL=/dev/null; mkdir -p $HOME
exec ${VB:-/root/r/tdev/debug/velt} "$@"
