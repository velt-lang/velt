// Node twin of frozen_type_views_any.velt: prints its .out.

const source = {
    n: 1,
    tag: "q",
    more: 0
};
const held = source;
const item = held;
item.tag = "r";
Object.freeze(source);
try {
    item.n = 3;
    console.log("written");
} catch (e) {
    console.log(e.message);
}
console.log(held);
const bare = {
    n: 4
};
Object.freeze(bare);
const tagged = bare;
try {
    tagged.tag = "new";
    console.log("written");
} catch (e) {
    console.log(e.message);
}
console.log(bare, "tag" in tagged);
try {
    bare.tag = "new";
    console.log("written");
} catch (e) {
    console.log(e.message);
}
