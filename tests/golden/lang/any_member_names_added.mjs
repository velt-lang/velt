// The Node twin of tests/golden/lang/any_member_names_added.velt; its .out is what Node 22 prints.
function show(what, o) {
    console.log(what, o.added, o.twice(4), "added" in o, "gone" in o, o.gone, "toString" in o);
    o.added = 6;
    console.log(what, o.added, Object.keys(o).join());
}
const pair = {
    x: 1,
    y: {
        z: 2
    }
};
const words = {
    one: "1",
    two: "2",
    three: "3",
    four: "4",
    five: "5"
};
for (const o of [
    pair,
    words
]){
    Object.defineProperty(o, "added", {
        value: 5,
        enumerable: false,
        writable: true
    });
    Object.defineProperty(o, "twice", {
        value: (n)=>n * 2
    });
}
show("pair", pair);
show("words", words);
console.log(pair.y.z, words.three, words.x);
try {
    pair.nothing();
} catch (e) {
    console.log(e instanceof TypeError);
}
