// An object with a function whose errors only its call's types tell is held as `any` in a program
// whose conversions keep extra keys (#5360).
function component(setup) {
  return { setup };
}
const plain = component((c) => c.slots.d);
const named = component((c) => (c.slots).d);
console.log(plain.setup({ slots: { d: 3 } }), named.setup({ slots: { d: 4 } }));

const read = (s) => (s).head;
const source = { d: 1, head: 2 };
console.log(read(source));

// Converted itself, with a key its type lacks.
const made = component(() => 5);
const typed = made;
console.log((typed).setup({ slots: {} }), Object.keys(typed));

// Such a function deeper in the object, and one that throws.
function deep(f) {
  return { a: { list: [{ f }] } };
}
console.log(deep((c) => c.s).a.list[0].f({ s: 6 }));
function checked(f) {
  return { f };
}
const limited = checked((t) => {
  if (t > 5) {
    throw new RangeError("too much");
  }
  return t;
});
try {
  console.log(limited.f(1), limited.f(9));
} catch (e) {
  console.log(e.message);
}
