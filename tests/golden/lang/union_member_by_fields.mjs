const LINE = { r: 0.25, g: 0.5 };
function kind(line) {
    return "r" in line ? `colour ${line.r}` : `sides ${line.top?.r ?? "-"}`;
}
const EDGE = { r: 0.5, g: 0.2 };
const TOP = { top: { r: 3, g: 4 } };
const NONE = {};
console.log("argument", kind(EDGE), kind(TOP), kind(LINE), kind({ r: 1, g: 2 }), kind(NONE), kind({}));
function returned() { return EDGE; }
async function later() { return EDGE; }
console.log("return", kind(returned()), kind(await later()));
const list = [EDGE, TOP, LINE];
const byName = new Map([["a", EDGE]]);
byName.set("b", TOP);
console.log("in others", list.map(kind).join(), [...byName.values()].map(kind).join());
function byDefault(x = EDGE) { return x === undefined ? "none" : kind(x); }
function nullable(x) { return x === null ? "null" : kind(x); }
console.log("default", byDefault(), byDefault(TOP), nullable(EDGE), nullable(null));
class Style {
    border = EDGE;
}
const props = { border: LINE };
let assigned = TOP;
assigned = EDGE;
console.log("stored", kind(new Style().border), kind(props.border), kind(assigned));
function two(x) { return "title" in x ? x.title : `sides ${x.top?.r ?? "-"}`; }
function ends(x) { return "left" in x ? `left ${x.left?.r}` : `top ${x.top?.r}`; }
const heading = { title: "Hi" };
const left = { left: { r: 5, g: 6 } };
console.log("interfaces", two(heading), two(TOP), ends(left), ends(TOP));
const both = { a: 1, b: 2 };
function show(x) { console.log(x, JSON.stringify(x)); }
function keys(x) { console.log(x, Object.keys(x).join()); }
show(both);
keys(both);
const forced = EDGE;
console.log(typeof forced);
const watched = new Proxy({ n: 1 }, { get: (t, k, own) => Reflect.get(t, k, own) });
console.log(watched.n);
