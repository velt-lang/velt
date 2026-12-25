// A function of fewer parameters than a signature is a value of the overloaded type, called with
// the ones it takes; a member of function type in a result written `T & { ... }` converts too.
const two = ((x) => x);
console.log(two(1, "a"), two("b", "c"), two(true));
const swap = two;
console.log(swap("d", "e"), swap(false));
function signal(t) { return { a: t.a, $set(n) { console.log('got', n.a); } }; }
const o = signal({ a: 1 });
console.log(o.a);
o.$set({ a: 5 });
function signal4(t) { return { a: t.a, $set: (n) => { console.log('got', n.a); } }; }
const g4 = signal4;
const o4 = g4({ a: 1 });
console.log(o4.a);
o4.$set({ a: 5 });
