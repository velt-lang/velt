function log(what, v) {
    console.log(what);
    return v;
}
function m(x) {
    return `${this.name}:${x}`;
}
const t = {
    name: "t",
    m: m
};
const p = new Proxy(t, {
    get (o, k) {
        console.log("trap", String(k));
        return o[k];
    }
});
console.log(p["m"](log("argument", 1)));
console.log(p["m"](2));
const o = {
    name: "o",
    m: m
};
const other = (x)=>"new " + x;
console.log(o["m"]((o.m = other, 1)), o["m"](2));
