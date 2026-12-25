#!/usr/bin/env bash
# Installs valgrind on an Ubuntu runner and leaves its packages in <dir>, for the Actions cache:
#   install.sh <dir>
# With packages in <dir> (an earlier run's) it installs those and downloads nothing. Otherwise it
# downloads them, with a time limit: on 2026-12-24 the runners' mirror sent 35 MB in 33 minutes
# (17.8 kB/s). apt's own timeouts see only a connection that stops, not a slow one. The second and
# last try leaves out the runners' own mirror (azure.archive.ubuntu.com) and gets more time.
# crates/xtask/src/valgrind_action_tests.rs tests it.
set -euo pipefail
dir=$1
mirrors=${APT_MIRRORS:-/etc/apt/apt-mirrors.txt}
# libc6-dbg: memcheck needs the C library's symbols to start a program.
packages=(valgrind libc6-dbg)

# Never under a time limit: a killed dpkg leaves packages half installed.
install() {
  sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends "$@"
}

# download <seconds>: the packages, and what they need that the image doesn't have, into $work.
download() {
  sudo timeout -k 10 "$1" sh -c '
    archives=$1; shift
    apt-get update -q &&
      apt-get install -y -q --no-install-recommends --download-only \
        -o Dir::Cache::archives="$archives" "$@"' sh "$work" "${packages[@]}"
}

shopt -s nullglob
debs=("$dir"/*.deb)
if [ ${#debs[@]} -gt 0 ]; then
  if install "${debs[@]}"; then
    valgrind --version
    exit
  fi
  echo "::warning::the cached valgrind packages don't install here; downloading them"
fi

work=$(mktemp -d)
mkdir "$work/partial"
if ! download 120; then
  echo "::warning::downloading valgrind failed or took over 2 minutes; trying again from another mirror"
  if [ -f "$mirrors" ] && grep -qv azure "$mirrors"; then
    sudo sed -i.bak /azure/d "$mirrors"
  fi
  download 600
fi
debs=("$work"/*.deb)
# None: the image has them all.
if [ ${#debs[@]} -gt 0 ]; then
  install "${debs[@]}"
fi
valgrind --version
mkdir -p "$dir"
rm -f "$dir"/*.deb
if [ ${#debs[@]} -gt 0 ]; then
  cp "${debs[@]}" "$dir"
fi
