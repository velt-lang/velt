const held = [];
function keep(r) {
    held.push(r);
}
function setAll(r, v) {
    for(const k in r)r[k] = v;
}
function source() {
    const attrs = {
        a: "x",
        b: "y"
    };
    keep(attrs);
    attrs["a"] = "z";
    attrs["c"] = "added";
    console.log(held[0]["a"], Object.keys(held[0]).join());
    delete attrs["b"];
    console.log("b" in held[0], Reflect.deleteProperty(attrs, "c"), "c" in held[0]);
    Object.defineProperty(attrs, "a", {
        value: "defined",
        enumerable: true,
        writable: true,
        configurable: true
    });
    console.log(held[0]["a"]);
    setAll(attrs, "all");
    console.log(held[0]["a"]);
    const d = attrs;
    d["a"] = "any";
    console.log(held[0]["a"], JSON.stringify(held[0]));
}
function wide() {
    const attrs = {
        a: "1"
    };
    keep(attrs);
    held[1]["b"] = "2";
    held[1]["a"] = undefined;
    console.log(Object.keys(attrs).join(), attrs["a"], attrs["b"]);
    const h = held[1];
    h.c = "3";
    delete held[1]["a"];
    console.log(JSON.stringify(attrs), attrs === held[1]);
    Object.assign(held[1], {
        d: "4"
    });
    console.log(attrs["d"], Object.entries(attrs).length);
}
function named() {
    const meta = {
        name: "a"
    };
    keep(meta);
    meta.name = "b";
    console.log(held[2]["name"]);
    const nums = {
        a: 1
    };
    const as = nums;
    as["b"] = 2;
    nums["a"] += 10;
    console.log(nums["b"], as["a"], Object.values(as).join());
}
const rests = [];
function rest(style) {
    const { name, ...rest } = style;
    rests.push(rest);
    for(let i = 0; i < 2; i++){
        keep(rest);
        rest["turn"] = String(i);
    }
    console.log(name, held.length, held[3]["turn"], held[3] === held[4], rests[0]["turn"]);
    return ()=>String(rest["turn"]);
}
function main() {
    source();
    wide();
    named();
    const later = rest({
        name: "n",
        turn: "none"
    });
    held[4]["turn"] = "last";
    console.log(later());
}
main();
