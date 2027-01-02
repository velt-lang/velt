const show = (p)=>[
        "x",
        "y",
        "z",
        "f",
        "o"
    ].filter((k)=>k in p).join() + "|" + Object.keys(p).join();
const src = {
    x: undefined,
    y: null,
    z: undefined,
    f: undefined,
    o: {
        a: undefined
    }
};
console.log(show(src), show(src));
const p2 = src;
console.log("a" in p2.o, Object.keys(p2.o).length, Object.keys({
    ...p2
}).join(), p2.x, p2.f === undefined);
const arr = [
    {
        x: undefined
    },
    {
        y: undefined
    },
    {},
    {
        x: 0
    }
];
console.log(arr.map(show).join(";"));
class K {
    x = undefined;
    y = "k";
}
const k = new K();
console.log(show(k));
const g = {
    get x () {
        return undefined;
    },
    y: "g"
};
console.log(show(g));
const r = {};
r["y"] = undefined;
const rr = r;
console.log(show(rr));
delete r["y"];
console.log(show(rr));
const j = JSON.parse('{"x":1,"y":null}');
console.log(show(j), JSON.stringify(j));
function each(ps) {
    return ps.map(show).join(" / ");
}
console.log(each([
    {
        x: undefined
    },
    src
]));
for(const q in src)console.log(q);
const { x = 5, ...rest } = src;
console.log(x, Object.keys(rest).join());
