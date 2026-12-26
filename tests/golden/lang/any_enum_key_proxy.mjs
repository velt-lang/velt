var Name = /*#__PURE__*/ function(Name) {
    Name["First"] = "first";
    Name["Last"] = "last";
    return Name;
}(Name || {});
var Place = /*#__PURE__*/ function(Place) {
    Place[Place["Zero"] = 0] = "Zero";
    Place[Place["One"] = 1] = "One";
    return Place;
}(Place || {});
const seen = new Proxy({
    first: 1
}, {
    get (t, k) {
        return typeof k + " " + String(k);
    },
    has (t, k) {
        console.log("has", typeof k, k);
        return true;
    },
    set (t, k, v) {
        console.log("set", typeof k, k, v);
        return true;
    },
    deleteProperty (t, k) {
        console.log("delete", typeof k, k);
        return true;
    }
});
console.log(seen["first"], seen[1], "last" in seen);
seen["last"] = 3;
delete seen["last"];
for (const k of [
    "first",
    "last"
]){
    console.log(seen[k], k in seen);
}
