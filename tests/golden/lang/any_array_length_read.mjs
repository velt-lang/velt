function len(x) {
    return x.length;
}
const words = [
    "a",
    "b",
    "c"
];
const pair = [
    4,
    "x"
];
console.log(len([
    1,
    2
]), len([]), words.length, pair.length);
const bytes = new Uint8Array(5);
const nested = {
    items: [
        1,
        2
    ]
};
console.log(len(bytes), nested.items.length);
const add = (a, b)=>a + b;
console.log(len(add));
class Holder {
    held;
    constructor(held){
        this.held = held;
    }
    async size() {
        await null;
        return this.held.length;
    }
}
new Holder([
    true,
    false
]).size().then((n)=>console.log(n));
