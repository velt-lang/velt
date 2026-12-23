// A generator held as `any` cast to a generator type of another element type, in a program where no
// generator throws: its values are converted one by one (#5864).
// Node twin: any_as_generator_other.mjs.
// check: no leaks
                              
function* people() {
  yield { name: "ada", age: 36 };
  yield { name: "alan", age: 41 };
}
const held = people();
for (const p of held) console.log(p.name);
function* numbers() {
  yield 1;
  yield 2;
}
const mixed = numbers();
for (const v of mixed) console.log(typeof v, v);
const same = numbers();
for (const v of same) console.log(v);
async function* later() {
  yield 3;
}
async function main() {
  const held = later();
  for await (const v of held) console.log(v);
}
main();
