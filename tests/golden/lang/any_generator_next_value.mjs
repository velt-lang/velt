// Node twin of tests/golden/lang/any_generator_next_value.velt.
function* echo() {
  const s = yield 1;
  console.log("got", s);
  const t = yield 2;
  console.log("then", t);
}

function* relay() {
  yield* echo();
}

function* sum() {
  let total = 0;
  while (true) {
    total += yield total;
  }
}

async function* ticks() {
  yield 1;
  yield 2;
}

async function main() {
  const e = echo();
  console.log(e.next());
  console.log(e.next("a"));
  console.log(e.next("b", "ignored"));
  console.log(e.next("c"));
  const r = relay();
  console.log(r.next());
  console.log(r.next("x"));
  console.log(r.next("y"));
  const s = sum();
  s.next();
  s.next(2);
  console.log(s.next(3));
  const a = ticks();
  console.log(await a.next());
  console.log(await a.next("unused"));
  console.log(await a.next());
}

main();
