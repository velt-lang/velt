// Node twin of any_object_extra_keys_slots.velt: its .out is this program's output.

function makeSlots(names) {
  const slots = Object.create(null);
  for (const name of names) {
    slots[name]= ()=> [name.length];
  }
  return slots;
}

function read(s) {
  const a = s;
  return `${a.head?.()} ${s.default?.()} ${a.foot?.()}`;
}

function setup(ctx) {
  const { slots }= ctx;
  return slots;
}

console.log(read(makeSlots([])));
console.log(read(makeSlots(["default"])));
console.log(read(makeSlots(["default", "head"])));
console.log(read(makeSlots(["head", "default", "foot"])));

const made = setup({ slots: makeSlots(["head", "default"]), n: 1 });
console.log(made.head?.(), made.default?.(), made.foot?.());
const plain = setup({ slots: { default: ()=> [1], foot: ()=> [3] }, n: 2 });
console.log(plain.foot?.(), plain.default?.(), "foot" in plain, "head" in plain);
