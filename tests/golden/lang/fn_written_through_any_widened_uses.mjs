function call1(h) {
    return h({ x: 5 });
}
function call2(h) {
    return h({ x: 5 }, "s");
}
function callv(h) {
    h({ x: 9 });
}
let log = [];
const big = [1, 2, 3];
const fx = (e) => e.x + big.length;
const gx = (e, s) => (e ? e.x : "-") + "/" + (s ?? "-");
const rest = (...all) => JSON.stringify(all);
const bad = (e) => {
    throw new Error("bad " + e.x);
};
const s = { f: () => 1, list: [] };
const a = s;
console.log(call1(s.f));
a.f = fx;
console.log(call1(s.f), a.f === fx, s.f === s.f);
a.g = gx;
console.log(call2(s.g), s.g());
a.g = rest;
console.log(call2(s.g), s.g());
a.f = bad;
try {
    console.log(call1(s.f));
}
catch (e) {
    console.log(e.message);
}
a.list.push((e) => {
    log.push("l" + e.x);
});
a.list.push(() => {
    log.push("none");
});
for (const h of s.list) {
    callv(h);
}
console.log(log.join());
const m = new Set();
m.add(s.f);
console.log(m.has(s.f), m.size);
class C {
    on = () => { };
    fire() {
        callv(this.on);
    }
}
const c = new C();
const ca = c;
ca.on = (e) => console.log("C", e.x);
c.fire();
ca["o" + "n"] = (e) => console.log("C2", e.x);
c.fire();
const later = {};
const la = later;
la.p = async (e) => e.x * 2;
async function callp(h) {
    return await h({ x: 21 });
}
console.log(await callp(later.p));
