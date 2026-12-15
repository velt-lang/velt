#!/usr/bin/env bash
# Rebuilds native/glfw and native/x11 from the upstream archives, checked against their SHA-256:
# GLFW 3.4's sources for X11 on Linux, and the Xlib and X extension headers they include (GLFW
# loads libX11 and its extensions with dlopen at run time, so only headers are needed).
#
# The one change to upstream: an `#include <X11/...>` becomes a quoted path relative to the file
# that includes it, because a package's C sources are compiled with the package root as the only
# include directory (`velt native build`). Run from packages/gui: `bash native/vendor.sh`.
set -euo pipefail

cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch() { # url sha256
  local file="$work/$(basename "$1")"
  curl -sSfL -o "$file" "$1"
  echo "$2  $file" | sha256sum -c --quiet -
  case "$file" in
    *.zip) (cd "$work" && unzip -q "$file") ;;
    *) tar xf "$file" -C "$work" ;;
  esac
}

X=https://xorg.freedesktop.org/releases/individual
fetch https://github.com/glfw/glfw/releases/download/3.4/glfw-3.4.zip b5ec004b2712fd08e8861dc271428f048775200a2df719ccf575143ba749a3e9
fetch $X/proto/xorgproto-2024.1.tar.xz 372225fd40815b8423547f5d890c5debc72e88b91088fbfb13158c20495ccb59
fetch $X/lib/libX11-1.8.10.tar.xz 2b3b3dad9347db41dca56beb7db5878f283bde1142f04d9f8e478af435dfdc53
fetch $X/lib/libXcursor-1.2.3.tar.xz fde9402dd4cfe79da71e2d96bb980afc5e6ff4f8a7d74c159e1966afb2b2c2c0
fetch $X/lib/libXrandr-1.5.4.tar.xz 1ad5b065375f4a85915aa60611cc6407c060492a214d7f9daf214be752c3b4d3
fetch $X/lib/libXinerama-1.1.5.tar.xz 5094d1f0fcc1828cb1696d0d39d9e866ae32520c54d01f618f1a3c1e30c2085c
fetch $X/lib/libXi-1.8.2.tar.xz d0e0555e53d6e2114eabfa44226ba162d2708501a25e18d99cfb35c094c6c104
fetch $X/lib/libXext-1.3.6.tar.xz edb59fa23994e405fdc5b400afdf5820ae6160b94f35e3dc3da4457a16e89753
fetch $X/lib/libXrender-0.9.12.tar.xz b832128da48b39c8d608224481743403ad1691bf4e554e4be9c174df171d1b97
fetch $X/lib/libXfixes-6.0.1.tar.xz b695f93cd2499421ab02d22744458e650ccc88c1d4c8130d60200213abc02d58

rm -rf glfw x11
mkdir -p glfw/include/GLFW glfw/src x11/X11/extensions x11/X11/Xcursor

g="$work/glfw-3.4"
cp "$g/LICENSE.md" glfw/
cp "$g/include/GLFW/glfw3.h" "$g/include/GLFW/glfw3native.h" glfw/include/GLFW/
for f in context.c init.c input.c monitor.c platform.c vulkan.c window.c egl_context.c \
  osmesa_context.c null_init.c null_monitor.c null_window.c null_joystick.c posix_module.c \
  posix_time.c posix_thread.c posix_poll.c linux_joystick.c x11_init.c x11_monitor.c \
  x11_window.c xkb_unicode.c glx_context.c internal.h platform.h mappings.h null_platform.h \
  null_joystick.h posix_time.h posix_thread.h posix_poll.h linux_joystick.h x11_platform.h \
  xkb_unicode.h; do
  cp "$g/src/$f" glfw/src/
done

# The headers GLFW's X11 backend includes, directly or through each other.
copy() { # archive path...
  local from="$work/$1"
  shift
  for f in "$@"; do cp "$from/include/X11/$f" "x11/X11/$f"; done
}
copy xorgproto-2024.1 X.h Xdefs.h Xfuncproto.h Xmd.h Xosdefs.h Xatom.h keysym.h keysymdef.h \
  extensions/XI2.h extensions/XKB.h extensions/XKBstr.h extensions/randr.h \
  extensions/render.h extensions/shapeconst.h extensions/xfixeswire.h
copy libX11-1.8.10 Xlib.h XKBlib.h Xresource.h Xutil.h cursorfont.h
copy libXcursor-1.2.3 Xcursor/Xcursor.h
copy libXrandr-1.5.4 extensions/Xrandr.h
copy libXinerama-1.1.5 extensions/Xinerama.h
copy libXi-1.8.2 extensions/XInput2.h
copy libXext-1.3.6 extensions/shape.h extensions/Xge.h
copy libXrender-0.9.12 extensions/Xrender.h
copy libXfixes-6.0.1 extensions/Xfixes.h
# Their licenses (MIT/X11 style), each as its archive names it.
for p in x11proto xextproto kbproto inputproto randrproto renderproto fixesproto; do
  cp "$work/xorgproto-2024.1/COPYING-$p" "x11/COPYING-$p"
done
for l in libX11-1.8.10 libXcursor-1.2.3 libXrandr-1.5.4 libXinerama-1.1.5 libXi-1.8.2 \
  libXext-1.3.6 libXrender-0.9.12 libXfixes-6.0.1; do
  cp "$work/$l/COPYING" "x11/COPYING-${l%-*}"
done

# `#include <X11/P>` -> `#include "<relative path to x11/X11/P>"`.
find glfw x11 -name '*.h' -o -name '*.c' | while read -r file; do
  rel=$(realpath --relative-to="$(dirname "$file")" x11)
  sed -i -E "s|#([[:space:]]*)include[[:space:]]*<X11/([^>]+)>|#\1include \"$rel/X11/\2\"|" "$file"
done
