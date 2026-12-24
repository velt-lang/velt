// A write through a record view (`x as Record<string, any>`) of an object that keeps keys its type
// lacks reaches such a key, or adds one, as a write through `any` does (#5360).

const src = {
    a: 1,
    b: "x"
};
const v = src;
const n = v;
const back = n;
const again = back;
console.log(again["b"], Object.keys(again).join());
again["a"] = 5;
console.log(n.a, again["a"]);
again["b"] = "changed";
console.log(again["b"], back.b);
again["c"] = 3;
console.log(JSON.stringify(again), back.c);
const named = {
    name: "n",
    tag: 1
};
const view = named;
view["tag"] = {
    deep: [
        1
    ]
};
view["name"] = "m";
view["size"] = 2;
view["tag"].deep.push(2);
console.log(named.name, JSON.stringify(named), Object.keys(view).join());
