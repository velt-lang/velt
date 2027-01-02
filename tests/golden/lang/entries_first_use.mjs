// Node twin of entries_first_use.velt.
// The first use of entries is inside a call that tries its argument's type.
const s = { a: 1, b: 2 };
const t = Object.fromEntries(Object.entries(s));
console.log(JSON.stringify(t), Object.keys(t).length);

// The extra key makes the same operation use the generated listing function.
const raw = { id: 3, extra: 4 };
const item = raw;
const copy = Object.fromEntries(Object.entries(item));
console.log(JSON.stringify(copy), Object.keys(copy).length);
const elements = Object.entries(item);
console.log(JSON.stringify(Object.fromEntries(elements)));
