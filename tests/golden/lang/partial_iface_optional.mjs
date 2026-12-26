class K {
    n = 4;
    name;
    status(c) {
        return c;
    }
}
const keys = (x)=>Object.keys(x).join();
function show(label, p) {
    const loop = [];
    for(const k in p)loop.push(k);
    console.log(label, "name" in p, Object.keys(p).join(), loop.join(), keys({
        ...p
    }), JSON.stringify(p));
}
const k = new K();
const p = k;
p.name = "t";
console.log(k.name);
p.name = undefined;
console.log(k.name, p.name);
const fresh = new K();
const q = fresh;
q.name = undefined;
console.log(fresh.name, "name" in q);
const lit = {
    n: 1,
    status: (c)=>c
};
show("left out", lit);
lit.name = "a";
show("written", lit);
const view = lit;
view.name = undefined;
show("undefined", view);
console.log(lit.name, "name" in lit);
delete view.name;
show("deleted", lit);
view.name = "b";
delete lit.name;
show("deleted", view);
show("undefined", {
    n: 1,
    name: undefined
});
const given = {
    n: 1,
    name: undefined,
    status: (c)=>c
};
show("given", given);
const e = {
    n: 1,
    name: "q"
};
delete e.name;
show("deleted", e);
const none = {};
none.name = undefined;
show("undefined", none);
delete none.name;
show("deleted", none);
const w = {
    n: 2,
    status (c) {
        return c + this.n;
    }
};
const wp0 = w;
console.log("name" in w, keys(w), Object.keys(wp0).join());
console.log("tag" in w, "free" in w, w.status(1));
w.tag = null;
w.free = undefined;
console.log("tag" in w, "free" in w, keys(w), w.tag, w.free);
const wp = w;
wp.name = "z";
console.log("name" in w, keys(w), Object.keys(wp0).join());
