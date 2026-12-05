// Node twin of tests/golden/lang/generator_default_value_throws.velt.
class Oops extends Error {}

function* boom(n, step = 1) {
  for (let i = 0; i < n; i += step) {
    if (i == 2) throw new Oops("at " + i);
    yield i;
  }
}

function main() {
  const b = boom;
  try {
    for (const v of b(5)) console.log(v);
  } catch (e) {
    console.log("caught " + (e instanceof Oops) + " " + e.message);
  }
  const f = boom;
  try {
    for (const v of f(5, undefined)) console.log(v);
  } catch (e) {
    console.log("caught typed " + e.message);
  }
}

main();
