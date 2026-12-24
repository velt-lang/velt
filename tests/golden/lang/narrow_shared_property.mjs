function early(r) {
    if (typeof r.value === "object") {
        return r.value.name;
    }
    if (typeof r.value === "string") {
        return r.value.toUpperCase();
    }
    return r.value + 1;
}
function cond(r) {
    return typeof r.value === "number" ? r.value + 1 : r.value.name;
}
function nested(o) {
    return typeof o.r.value !== "number" ? o.r.value.name : o.r.value + 1;
}
function after(r) {
    if (r.kind === "a") {
        if (typeof r.v !== "number") {
            return "a string";
        }
    }
    else {
        if (typeof r.v !== "string") {
            return "b boolean";
        }
    }
    const v = r.v;
    return typeof v + " " + String(v);
}
class Cell {
    r;
    constructor(r) {
        this.r = r;
    }
    show() {
        return typeof this.r.value === "number" ? this.r.value.toFixed(1) : this.r.value.name;
    }
}
console.log(early({ t: "x", value: 1 }), early({ t: "x", value: "s" }), early({ t: "y", value: { name: "y" } }));
console.log(cond({ value: 1 }), cond({ value: { name: "z" } }), nested({ r: { value: 4 } }), nested({ r: { value: { name: "q" } } }));
console.log(after({ kind: "a", v: 1 }), "|", after({ kind: "a", v: "s" }), "|", after({ kind: "b", v: "t" }), "|", after({ kind: "b", v: true }));
console.log(new Cell({ value: 2 }).show(), new Cell({ value: { name: "c" } }).show());
const rs = [{ value: 5 }, { value: { name: "e" } }];
console.log(typeof rs[0].value === "number" ? rs[0].value + 1 : rs[0].value.name, rs.map((r) => (typeof r.value === "number" ? r.value : r.value.name)).join());
