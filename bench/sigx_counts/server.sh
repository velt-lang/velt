# Sourced by sigx_ir.sh and sigx_alloc.sh: one counted run of a page server.

fail() { echo "${0##*/}: $*" >&2; exit 1; }

command -v valgrind > /dev/null || fail "valgrind isn't installed"

# serve <requests> <valgrind's log> <valgrind argument>...: starts $bin on $port under valgrind,
# requests $path <requests> times, one after the other, and stops it. Exits with an error when the
# server doesn't start or a request fails, as the counts would be of something else.
serve() {
  local n=$1 log=$2 url=http://127.0.0.1:$port ready= i; shift 2
  curl -s "$url/small" -o /dev/null && fail "port $port is in use"
  PORT=$port VELT_THREADS=1 valgrind "$@" "$bin" > /dev/null 2> "$log" &
  local p=$!
  for ((i = 0; i < 900; i++)); do
    curl -sf "$url/small" -o /dev/null && { ready=1; break; }
    kill -0 $p 2> /dev/null || { tail -n 5 "$log" >&2; fail "$bin ended before it answered"; }
    sleep 0.1
  done
  [[ $ready ]] || { kill -KILL $p; fail "$bin didn't answer $url/small within 90 s"; }
  for ((i = 1; i <= n; i++)); do
    curl -sSf "$url$path" -o /dev/null || { kill -KILL $p; fail "request $i of $path failed"; }
  done
  kill -TERM $p; wait $p 2> /dev/null
}
