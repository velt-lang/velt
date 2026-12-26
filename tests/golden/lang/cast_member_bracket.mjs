const KEY = "flag";
const NAME = "name";
function tests(x) {
    const out = [];
    out.push(x["flag"] ? "yes" : "no");
    out.push(!x["flag"]);
    out.push(x["name"] ?? "none");
    out.push(typeof x["n"]);
    out.push(x["name"] === undefined);
    out.push(x["n"] > 1);
    out.push(x?.["name"] ?? "none");
    out.push(x["kind"] === "flags");
    if (x[KEY]) {
        out.push("key");
    }
    out.push(typeof x[NAME], x[NAME] ?? "?");
    out.push(x[`flag`] && x["n"] < 3 ? "both" : "not both");
    console.log(out.join(" "));
}
tests({
    flag: true,
    name: "a",
    n: 2,
    kind: "flags"
});
tests({
    n: 0,
    kind: "flags"
});
tests({
    other: "o"
});
tests("text");
tests([
    1,
    2
]);
class Held {
    name = "held";
}
function name(x) {
    return `${x["name"] ?? "none"} ${typeof x[NAME]} ${x["name"] ? 1 : 0}`;
}
console.log(name(new Held()), name({
    other: "o"
}), name({
    n: 1,
    kind: "flags",
    name: "f"
}));
function element(x, i) {
    return typeof x[i];
}
console.log(element([
    1
], 0), typeof [
    1,
    "a"
][1]);
