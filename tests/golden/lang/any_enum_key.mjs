var Name = /*#__PURE__*/ function(Name) {
    Name["First"] = "first";
    Name["Last"] = "last";
    return Name;
}(Name || {});
var Place = /*#__PURE__*/ function(Place) {
    Place[Place["Zero"] = 0] = "Zero";
    Place[Place["Two"] = 2] = "Two";
    return Place;
}(Place || {});
var Fixed = /*#__PURE__*/ function(Fixed) {
    Fixed["Size"] = "size";
    return Fixed;
}(Fixed || {});
function named(o, k) {
    return o[k];
}
function main() {
    const o = {
        first: 1,
        last: "z",
        size: 3
    };
    console.log(o["first"], o["last"], o["size"], o?.["first"]);
    o["first"] = 5;
    o["first"] += 2;
    o["size"]++;
    console.log(o.first, o.size);
    const xs = [
        "a",
        "b",
        "c"
    ];
    console.log(xs[0], xs[2]);
    xs[0] = "A";
    console.log(xs.join(""));
    for (const k of [
        "first",
        "last"
    ]){
        console.log(k, o[k], named(o, k));
        o[k] = k + "!";
    }
    console.log(o.first, o.last);
    const at = 2;
    xs[at] = xs[at] + xs[2];
    console.log(xs[2]);
    const r = {};
    r["first"] = 1;
    r["last"] = 2;
    console.log("first" in r, "last" in r, "size" in r, 2 in xs);
    delete r["first"];
    console.log("first" in r, Object.keys(r).join());
    const f = {
        first: (n)=>n * 2
    };
    console.log(f["first"](4));
}
main();
