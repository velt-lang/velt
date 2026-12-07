// Node twin of tests/golden/lang/any_generator_spread_next.velt.
class Oops extends Error {}

function* top(n) {
  for (let i = 0; i < n; i++) yield i;
}

function* boom(n, step) {
  for (let i = 0; i < n; i += step) {
    if (i == 2) throw new Oops("at " + i);
    yield i;
  }
}

function* words() {
  yield "a";
  yield "b";
}

function main() {
  const h= top(3);
  console.log([...h]);
  console.log([...h]);
  const w= words();
  console.log([0, ...w, 9]);
  const g= top(4);
  console.log(g.next().value, g.next().value);
  console.log([...g]);
  console.log(g.next().done);
  const f= boom;
  try {
    const it = f(5, 1);
    console.log(it.next().value);
    console.log(it.next().value);
    console.log(it.next().value);
  } catch (e) {
    console.log("caught next " + (e instanceof Oops) + " " + e.message);
  }
  const b= boom(5, 1);
  try {
    console.log([...b]);
  } catch (e) {
    console.log("caught spread " + (e instanceof Oops) + " " + e.message);
  }
  console.log(b.next().done);
}

main();
