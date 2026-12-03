// Node twin of global_this_bound_symbol_keys.velt.

function keys(globalThis) {
  const o = {};
  o[globalThis.Symbol.iterator] = 1;
  return Object.keys(o);
}

function read(globalThis, r) {
  return r[globalThis.Symbol.iterator];
}

function literal(globalThis) {
  const o = { [globalThis.Symbol.iterator]: 1 };
  return Object.keys(o);
}

console.log(keys({ Symbol: { iterator: "it" } }));
console.log(read({ Symbol: { iterator: "k" } }, { k: 7 }));
console.log(literal({ Symbol: { iterator: "kk" } }));
