const wide = (j) => {
    if (j !== null) {
        console.log(j.kind, j);
    }
};
const more = (j) => (typeof j === "string" ? j : j.kind);
function f(js) {
    if (js[0].kind === "a") {
        js.shift();
        const v = js[0];
        wide(v);
        console.log(more(v), v.kind, `${v.kind}`);
        const w = v;
        console.log(w);
        const list = [v];
        console.log(list);
    }
}
f([
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
]);
f([
    { kind: "a", n: 1 },
    { kind: "a", n: 2 },
]);
function g(js) {
    if (js[0].kind === "a") {
        const v = js[0];
        wide(v);
        console.log(v.n, more(v));
        js.shift();
        wide(v);
        if (v.kind === "a") {
            wide(v);
            console.log(v.n);
        }
    }
}
g([
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
]);
