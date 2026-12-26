// The Node twin of tests/golden/lang/any_concat_proxied.velt; its .out is what Node 22 prints.
const base = [
    1,
    2
];
const read = [];
const seen = new Proxy([
    3,
    4
], {
    get: (t, k)=>{
        read.push(String(k));
        return t[k];
    }
});
const plain = new Proxy([
    5,
    6
], {});
const twice = new Proxy(plain, {});
const object = new Proxy({
    length: 1
}, {});
const joined = base.concat(seen);
console.log(joined.length, joined.join());
console.log(read.filter((k)=>k === "0" || k === "1").join());
console.log(base.concat(plain, twice, 7, [
    8
]).length);
console.log(base.concat([
    plain
]).length, base.concat(object).length);
const flat = base.flatMap((x)=>x === 1 ? plain : [
        x,
        x
    ]);
console.log(flat.length, flat.join());
console.log(base.flatMap((x)=>[
        plain
    ]).length, base.flatMap((x)=>object).length);
const texts = [
    "a"
];
const names = new Proxy([
    "b",
    "c"
], {});
console.log(texts.concat(names).join("-"), texts.flatMap((x)=>names).join("-"));
