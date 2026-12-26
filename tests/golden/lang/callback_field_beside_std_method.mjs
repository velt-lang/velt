// Functions in object literals, read as values: the program calls none of them as a method of the
// literal, only maps', arrays' and strings' methods of the same names.

const counted = { n: 5, hit() { return this.n; } };
const seven = () => 7;
const given = seven;
const { hit } = counted;

const named = { get: given, push: given, slice: given };
const { get, push, slice } = named;

const list = [1];
list.push(2);
const map = new Map([[1, 2]]);
console.log(get(), push(), slice(), typeof hit, counted.hit());
console.log(list.slice(1), map.get(1), "abc".slice(1), JSON.stringify({ a: [1] }));
