// Node twin of any_literal_this_value.velt.
const obj = {
  n: 5,
  twice() {
    return this.n * 2;
  },
  add(k, s) {
    return s + (this.n + k);
  },
  async later(k) {
    return this.n + k;
  },
};

const f = Reflect.get(obj, "twice", obj);
console.log(f.call(obj));
console.log(typeof f, typeof obj.add);
console.log(Reflect.get(obj, "twice").call(obj));

const add = obj.add;
console.log(add.call(obj, 1, "call:"));
console.log(add.apply(obj, [2, "apply:"]));
const bound = add.bind(obj, 3);
console.log(bound("bind:"));
console.log(obj.add(4, "slot:"));

async function main() {
  const later = obj.later;
  console.log(await later.call(obj, 10));
  console.log(await obj.later(20));
}
await main();
