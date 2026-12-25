# Sourced, with the compiler as its argument, by the scripts here that build bench/web, bench/chat
# or bench/feed: these depend on the database packages of github.com/velt-lang/db by git, and a
# compiler that cargo built fetches nothing itself (`target/release/velt` is the compiler alone).
# Builds this checkout's `velt` command (packages/velt-cli) with it, once, and names it in
# `$VELT_CLI`, which the compiler asks, and the compiler in `$VELT_COMPILER`, which the command
# needs in turn. An installed velt has both, and a `$VELT_CLI` already set is kept.
#
#   . "$ROOT/bench/velt_cli.sh" "$VELT"
#
# `$VELT_NATIVE_FROM_SOURCE=1` lets the sqlite package's C sources build here: a package from git
# brings no prebuilt library (docs/internals/contracts/native_abi.md).
export VELT_NATIVE_FROM_SOURCE=1
if ! [ -x "$(dirname "$1")/veltc" ]; then
  VELT_COMPILER=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
  export VELT_COMPILER
  if [ -z "${VELT_CLI:-}" ]; then
    velt_cli_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
    velt_cli=${CARGO_TARGET_DIR:-$velt_cli_root/target}/velt-cli/velt
    mkdir -p "$(dirname "$velt_cli")"
    echo "building packages/velt-cli, which fetches the packages..." >&2
    if ! (cd "$velt_cli_root/packages/velt-cli" && "$VELT_COMPILER" build --release src/main.velt -o "$velt_cli" >&2); then
      echo "$0: building packages/velt-cli failed; name an installed velt in VELT_CLI" >&2
      exit 1
    fi
    export VELT_CLI=$velt_cli
  fi
fi
