function count(a, b, c, d) {
    return a.length + b.length + c.length + d.length;
}
function rest(...xs) {
    return xs.length;
}
const f = (x) => x.length;
const w = ["ltr"];
const o = { ways: ["a", "a"], quoted: [1] };
const one = 5;
const t = [one];
const m = ["a"];
console.log(w[0], count(["a"], [-1, -1], [true], []), rest("a", "a"), f([1.5]), o.ways.length);
console.log(o.quoted[0], t.join(), m.concat(["a"]).join("-"));
