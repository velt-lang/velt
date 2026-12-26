const s = "héllo😀";
const v = s;
console.log(v.length);
console.log(s.length, s.length + 1);
function len(x) {
    return x.length;
}
console.log(len(s), len(s));
const us = [
    "ab",
    [
        1
    ],
    {
        length: 9
    },
    "",
    new Uint8Array(3)
];
for (const u of us){
    console.log(len(u), u.length);
}
class Box {
    value;
    constructor(value){
        this.value = value;
    }
    size() {
        const l = this.value;
        if (l.length > 3) {
            return l.length;
        }
        return -l.length;
    }
    static of(x, by) {
        return x.length * by;
    }
}
console.log(new Box("abcd").size(), new Box("ab").size(), new Box([
    1,
    2,
    3,
    4,
    5
]).size(), Box.of(s, 2));
function empty(x) {
    return x.length === 0;
}
console.log(empty(""), empty("a"), empty([]), empty({
    length: 0
}));
const wide = s;
console.log(wide.size ?? "none", wide.length);
async function later(x) {
    const h = x;
    await null;
    return h.length;
}
console.log(await later("abc"));
const m = us.map((u)=>u.length).join();
console.log(m);
