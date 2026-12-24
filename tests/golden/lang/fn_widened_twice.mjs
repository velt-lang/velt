const slot = { h: () => { } };
const sa = slot;
sa.h = (e, k) => console.log(e.x, k);
function inner(h) {
    h({ x: 5 }, "key");
}
function outer(h) {
    inner(h);
}
outer(slot.h);
const press = (e) => console.log("pressed", e.x);
const props = {};
const p = props;
let ls = [];
function on(h) {
    ls.push(h);
}
function off(h) {
    ls = ls.filter((q) => q !== h);
}
p.onPress = press;
on(props.onPress);
p.onPress = press;
off(props.onPress);
console.log(ls.length);
on(props.onPress);
const u = ls[0];
console.log(u === press, ls[0] === ls[0]);
const keyed = new Set([press]);
console.log(keyed.has(ls[0]));
const s = { h: () => undefined };
const a = s;
a.h = (e) => {
    console.log("effect", e);
    return () => console.log("cleanup");
};
function use(h) {
    h({ x: 1 })?.();
}
use(s.h);
// typed hides, twice
const l = (x, y) => `${x} ${y}`;
const l1 = l;
const l2 = l1;
console.log(l2(1, 2), l());
function decl(x) {
    return "d" + x;
}
const d1 = decl;
const d2 = decl;
const w1 = d1;
const w2 = d2;
console.log(w1 === w2, w1(3));
console.log(l1 === l);
