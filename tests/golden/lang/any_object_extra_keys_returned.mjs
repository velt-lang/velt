// A converted object keeps a key only a value that came back through `any` has: one a function, a
// method, a promise or a map held as `any` gives (#5360).


const full = () => ({ d: 1, head: 2 });
const show = (s) => {
  const a = s;
  return `${a.head} ${Object.keys(a).join()} ${s.d}`;
};

const give = full;
console.log(show(give()));
const kept = new Map([[1, full()]]);
console.log(show(kept.get(1)));
const later = Promise.resolve(full());
later.then((x) => console.log(show(x)));
const task = async () => full();
task().then((x) => console.log(show(x)));
