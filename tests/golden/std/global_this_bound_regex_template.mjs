const re = /`/;
function keys(globalThis) {
  const o = {};
  o[globalThis.Symbol.iterator] = 1;
  return Object.keys(o);
}
console.log(re.test("`"), keys({ Symbol: { iterator: "re" } }));
const q = `end`;
console.log(q);
const h = { Symbol: { iterator: "arrow" } };
const s = `${((globalThis) => {
  const o = {};
  o[globalThis.Symbol.iterator] = 1;
  return Object.keys(o).join(",");
})(h)}`;
console.log(s);
