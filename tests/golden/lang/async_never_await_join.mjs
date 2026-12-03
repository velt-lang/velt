// The Node twin of tests/golden/lang/async_never_await_join.velt; its .out is what Node 22 prints.
async function stop(s) { console.log("stop " + s); process.exit(5); }
async function fail(s) { throw new Error("fail " + s); }

function show(n, s) {
  return `${n}:${s}`;
}

async function main() {
  const ok = Number("1") == 1;
  const v = ok ? "v" : null;
  const a = ok ? 3 : await stop("a");
  const b = !ok ? await stop("b") : "b";
  const c = v ?? await stop("c");
  const d = v || await stop("d");
  const e = !ok && await stop("e") ? 1 : 2;
  console.log(a, b, c, d, typeof e);
  const n = ok ? (v != null ? 4 : await stop("n1")) : await stop("n2");
  console.log(n);
  console.log(show(ok ? 5 : await stop("arg"), v ?? await stop("arg2")));
  const w = ok ? 6 : await fail("w");
  console.log(w);
  try {
    const x = !ok ? 7 : await fail("x");
    console.log("not reached", x);
  } catch (err) {
    console.log(err.message);
  }
  const z = !ok ? 8 : await stop("end");
  console.log("not reached", z);
}

main();
