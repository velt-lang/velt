// Node twin of any_as_generator_from_fn.velt.
class Bad extends Error {}

function* inner(n) {
  try {
    yield 1;
    if (n === "bad") {
      throw new Bad(n);
    }
    yield 2;
  } finally {
    console.log("closed", n);
  }
}

const held = inner("held");
const get = () => held;
for (const v of get()) {
  console.log(v);
  break;
}
console.log("after held", held.next().done);

const make = (n) => inner(n);
for (const v of make("made")) {
  console.log(v);
}

const member = inner("member");
const object = { get: () => member };
for (const v of object.get()) {
  console.log(v);
  break;
}
console.log("after member", member.next().done);
