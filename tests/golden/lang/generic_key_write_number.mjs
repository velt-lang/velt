// A number key written into a `Record` through a generic function names the property its text does,
// in a program that prints no number (#5654).
function put(raw, k, v) {
    raw[k] = v;
}
const r = {};
put(r, 1.5, "v".repeat(30));
put(r, -0, "z");
put(r, 1e21, "big");
console.log(Object.keys(r).join("|"));
