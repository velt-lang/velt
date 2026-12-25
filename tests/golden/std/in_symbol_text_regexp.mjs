// Node twin of in_symbol_text_regexp.velt.
const r = /a/g;
const k = "[Symbol.replace]";
console.log("[Symbol.replace]" in r, k in r, Symbol.replace in r, "exec" in r);
console.log(Reflect.has(r, k), Reflect.has(r, Symbol.replace), Reflect.has(r, "exec"));
const plain = new Proxy({
    a: 1
}, {});
console.log(k in plain, "a" in plain);
const traps = new Proxy({
    a: 1
}, {
    has: (_t, q)=>String(q).startsWith("[")
});
console.log(k in traps, "[Symbol.split]" in traps, "a" in traps);
