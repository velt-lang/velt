const h = {
    f: (x)=>x - 1,
    g: (x, y)=>`${x}${y ?? "-"}`,
    n: 4
};
if (h.n !== null) {
    console.log(h.n + 1);
}
if (h.f !== null) {
    console.log(h.f(4));
}
if (h.g) {
    console.log(h.g(1), h.g(2, "b"));
}
console.log(h.f ? h.f(10) : "none", h.f?.(3));
const none = {
    f: null,
    g: undefined,
    n: null
};
console.log(none.f ? none.f(1) : "none", none.g ? none.g(1) : "none", none.f?.(1) == null);
function call(o, x) {
    if (o.f === null) {
        return -1;
    }
    return o.f(x) + (o.g !== undefined ? o.g(x).length : 0);
}
console.log(call(h, 5), call(none, 5));
const values = {
    name: "values",
    other: 1
};
function run(r) {
    try {
        const o = r;
        const run = o.run;
        return `${o.name} ${run(2)}`;
    } catch (e) {
        return e.name;
    }
}
console.log(run(values));
values["run"] = (x)=>x * 10;
console.log(run(values), run({
    name: "short",
    run: ()=>5
}));
values["run"] = "text";
console.log(run(values));
const named = {
    name: "same",
    run: (x)=>x
};
console.log(named.run === named.run, named.run(3));
