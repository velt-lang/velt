function hasName(obj) {
    return "name" in obj ? "has" : "not";
}
function hasKey(obj, key) {
    return key in obj;
}
function keys(obj) {
    let s = "";
    for(const k in obj){
        if (k in obj && Object.hasOwn(obj, k)) {
            s += k + ";";
        }
    }
    return s;
}
const m = {
    name: "a",
    content: "b"
};
const empty = {};
const ctx = {
    metas: [
        m,
        empty
    ]
};
console.log(hasName(m), hasKey(m, "content"), hasKey(m, "none"), hasKey(m, "toString"), keys(m));
console.log(hasName(empty), hasKey(empty, "name"), hasKey(empty, "toString"), keys(empty) === "");
ctx.metas[0].name = "c";
ctx.metas[0].late = "d";
delete ctx.metas[0].content;
ctx.metas[1].name = "e";
console.log(hasName(m), hasKey(m, "content"), hasKey(m, "late"), keys(m), m.name);
console.log(hasName(empty), keys(empty), empty.name);
