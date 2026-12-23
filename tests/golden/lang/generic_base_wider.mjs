// Node twin of generic_base_wider.velt: prints its .out.

class Base {
    name;
    def;
    count = 0;
    last = null;
    constructor(name, def){
        this.name = name;
        this.def = def;
    }
    same(v) {
        this.count++;
        return v === this.def;
    }
    many(v) {
        return [
            this.parse(v),
            this.def
        ];
    }
    optional() {
        return false;
    }
    describe(s) {
        this.count += s.length;
        return this;
    }
    get size() {
        return this.name.length;
    }
}
class Str extends Base {
    constructor(){
        super("str", "d");
    }
    parse(v) {
        return this.last = String(v);
    }
}
class Num extends Base {
    constructor(){
        super("num", 7);
    }
    parse(v) {
        return this.last = Number(v);
    }
    optional() {
        return true;
    }
}
const str = new Str();
const shape = {
    a: str,
    b: new Num()
};
for (const [k, s] of Object.entries(shape)){
    console.log(k, s.parse("5"), s.last, s.optional(), s.name, s.def, s.size, s.many("6"));
    console.log(s.same(s.def), s.describe("four").count);
    if (s instanceof Str) {
        console.log("a Str", s.parse(1).length, s === str);
    }
}
console.log(shape, {
    one: shape["b"]
});
shape["a"].count = 10;
console.log(str.count, str);
const all = [
    new Str(),
    new Num()
];
console.log(all.map((s)=>s.parse("1")), all, all.length);
const either = [
    new Str(),
    new Num()
];
for (const b of either){
    const v = b.parse("4");
    console.log(typeof v === "string" ? v.length : v + 1, b.last, b.same(v));
}
const maybe = new Str();
console.log(maybe.parse(5)?.length);
const byName = new Map([
    [
        "s",
        new Str()
    ],
    [
        "n",
        new Num()
    ]
]);
console.log(byName.get("n").parse("8") + 1, byName);
function first(b, other) {
    return other ?? b;
}
console.log(first(str) === str, first(str, new Num()).parse("9"));
class Box {
    v;
    constructor(v){
        this.v = v;
    }
    get() {
        return this.v;
    }
    set(v) {
        this.v = v;
    }
}
class Word extends Box {
}
class Pair extends Box {
    second = 2;
}
const boxes = [
    new Word("w"),
    new Pair(5),
    new Box(true),
    new Box("own")
];
for (const b of boxes){
    console.log(b.get(), b.v, b instanceof Word, b instanceof Box);
}
const pair = new Pair(1);
const wide = pair;
pair.v = 3;
console.log(wide.get(), wide === pair, boxes);
class Obj extends Base {
    shape;
    constructor(shape){
        super("obj", {}), this.shape = shape;
    }
    parse(v) {
        const from = v;
        const out = {};
        for (const k of Object.keys(this.shape)){
            out[k] = this.shape[k].parse(from[k]);
        }
        return out;
    }
}
const o = new Obj({
    a: new Str(),
    b: new Num(),
    c: new Str().describe("c")
});
console.log(o.parse({
    a: 1,
    b: "2",
    c: true
}));
