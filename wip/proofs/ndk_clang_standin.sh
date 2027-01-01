#!/bin/bash
# A stand-in for the NDK's clang: this machine's, with the headers and stubs beside it.
here=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)
[ "$1" = -cc1 ] && exec /usr/bin/clang "$@"
lld=$(ls /root/.rustup/toolchains/1.99*/lib/rustlib/*/bin/gcc-ld/ld.lld | head -1)
more=(--sysroot="$here/sysroot" -resource-dir "$here/lib/clang/18")
case " $* " in *" -c "*|*" -E "*|*" -S "*) ;; *) more+=(-fuse-ld="$lld" -nodefaultlibs -lc -Wno-unused-command-line-argument);; esac
exec /usr/bin/clang "$@" "${more[@]}"
