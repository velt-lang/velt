const show = (r)=>Object.entries(r).join(" ");
const r = {
    b: 1,
    a: 2
};
r.c = 3;
r["1x"] = 4;
console.log(show(r));
r["10"] = 5;
r["9"] = 6;
console.log(show(r));
r["9"] = 7;
r["1x"] = 8;
r.d = 9;
console.log(show(r));
delete r["10"];
delete r["9"];
r["01"] = 10;
r["4294967295"] = 11;
console.log(show(r));
r["4294967294"] = 12;
r[String(0)] = 13;
console.log(show(r), JSON.stringify(r));
const parsed = JSON.parse('{"z":1,"2":2,"y":3,"1":4}');
parsed["2"] = 20;
parsed["0"] = 0;
console.log(show(parsed), show({
    ...parsed,
    q: 5,
    "3": 6
}));
const e = {};
for (const k of [
    "7",
    "k7",
    "",
    "3",
    "k7",
    "3"
]){
    e[k] = (e[k] ?? 0) + 1;
}
console.log(show(e), Object.keys(e).length);
var Key = /*#__PURE__*/ function(Key) {
    Key["One"] = "1";
    Key["A"] = "a";
    return Key;
}(Key || {});
const byEnum = {
    ["a"]: 1
};
byEnum["1"] = 2;
console.log(Object.keys(byEnum).join());
