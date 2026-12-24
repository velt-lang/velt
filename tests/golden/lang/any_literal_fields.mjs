function flip(m) {
    return m === "on" ? "off" : "on";
}
function step(n) {
    return n === 1 ? 2 : 1;
}
class Lamp {
    mode = "on";
    kind = "lamp";
    set(m) {
        this.mode = m;
        return m;
    }
    get current() {
        return this.mode;
    }
    set current(m) {
        this.mode = m;
    }
    maybe(m) {
        return m;
    }
}
const s = {
    mode: "on",
    level: 1,
    ratio: 0.5,
    sure: true,
    next: "off",
    last: null
};
const a = s;
a.mode = "off";
a.level = 2;
a.ratio = 1.5;
a.sure = "no";
a.next = "on";
a.last = "off";
console.log(s, a.mode, a.level, a.next);
a.last = null;
a["mode"] = "on";
for (const k of [
    "mode",
    "next"
])a[k] = flip(a[k]);
console.log(s.mode, s.next, s.last);
const f = flip;
console.log(f("off"), f(f("off")));
const o = {
    flip,
    step
};
console.log(o.flip("on"), o.step(1), o.step(o.step(1)));
const typed = o.flip;
console.log(typed("on"));
const lamp = new Lamp();
const l = lamp;
l.mode = "off";
console.log(lamp.mode, l.current, l.kind);
const tagged = {
    tag: "t",
    ok: true,
    n: 1
};
const ta = tagged;
ta.tag = "t";
ta.ok = true;
ta.n = 1;
console.log(tagged, ta.tag, ta.ok, ta.n);
console.log(l.set("on"), lamp.mode);
l.current = "off";
console.log(lamp.mode, l.maybe("on"), l.maybe());
const p = new Proxy(s, {});
p.mode = "on";
p.level = 1;
console.log(s.mode, s.level, p.mode, p.level);
const traced = new Proxy({
    mode: "on",
    level: 1
}, {
    get (t, k) {
        return t[k];
    },
    set (t, k, v) {
        t[k] = v;
        return true;
    }
});
traced.mode = flip(traced.mode);
traced.level = step(traced.level);
console.log(traced.mode, traced.level);
const modes = [
    "on",
    "off"
];
const ms = modes;
ms[0] = "off";
ms.push("on");
console.log(modes);
const same = [
    "a"
];
const sa = same;
sa[0] = "a";
sa.push("a");
console.log(same, sa[1]);
const byName = {
    x: "on"
};
const r = byName;
r.x = "off";
r.y = "on";
console.log(byName);
console.log(JSON.stringify(a), Object.keys(a).join());
