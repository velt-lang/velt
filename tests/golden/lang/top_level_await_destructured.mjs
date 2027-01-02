// What a top-level destructuring of an awaited value binds, read by functions, and constants made from it.
async function load() { await Promise.resolve(); return { data: [1, 2], name: "x", rest: { a: 1 } }; }
const { data, name: title } = await load();
const [p, q] = await Promise.all([Promise.resolve(1), Promise.resolve("z")]);
function show() { return data.length + title + p + q; }
console.log(show());
const twice = data.length * 2;
function more() {
  return twice + data[1];
}
console.log(more());
