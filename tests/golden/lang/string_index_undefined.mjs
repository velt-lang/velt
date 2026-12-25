// Node twin of string_index_undefined.velt.
const s = "ab";
let i = 7;
function f(x) {
    return x === undefined ? "U" : x;
}
console.log(s[7] === undefined, s[7] ?? "none", typeof s[7], JSON.stringify({
    c: s[7]
}));
console.log(s[i], s[-1], s[0], [
    s[i],
    s[1]
], {
    a: s[i],
    b: s[0]
});
console.log(`<${s[i]}>`, "x" + s[i], s[i] + "x", s[i] + s[0], `${s[1]}`);
console.log(f(s[i]), f(s[0]), String(s[i]), String(s[1]));
console.log(s[i] == null, s[i] != null, s[i] === null, s[i] !== null, s[0] === null);
console.log(s[i] === "a", s[i] === "", s[i] !== "", s[i] === s[8], s[0] === "a");
console.log(s[i] < "a", s[i] <= "a", s[i] > "a", "a" > s[i], "a" >= s[i], s[0] <= "a", "b" > s[0]);
console.log(s[i]?.toUpperCase(), s[0]?.toUpperCase(), s[i]?.length ?? -1, s[1]?.length ?? -1);
console.log(typeof s[i] === "undefined", typeof s[i] === "string", typeof s[0] === "string");
const u = s[i];
const a = s[i];
const k = s[0];
console.log(u, a, k, a === undefined);
console.log(JSON.stringify([
    s[i],
    s[0]
]), JSON.stringify({
    x: {
        y: s[i],
        z: s[1]
    }
}));
let t = "t";
t += s[i];
t += s[0];
console.log(t);
console.log(s[i] ? 1 : 2, !s[i], s[i] || "or", s[0] && "and");
const list = [];
list.push(s[i], s[0]);
console.log(list);
const m = new Map();
m.set("k", s[i]);
console.log(m);
console.log("é😀"[1], "é😀"[4], ""[0], "é😀"[4] ?? "end");
