class Item {
    name;
    next = null;
    constructor(name){
        this.name = name;
    }
}
class Table {
    flags = [
        true,
        false,
        true
    ];
    rows = [
        [
            1,
            0,
            2
        ],
        [],
        [
            0,
            3
        ]
    ];
    nodes = [
        new Item("a"),
        new Item("b")
    ];
}
const INDEXES = [
    -2,
    -1,
    -0,
    0,
    1,
    2,
    3,
    NaN,
    Infinity,
    -Infinity,
    4294967296,
    2 ** 53
];
function forms(name, i, t, texts, maybe) {
    const out = [];
    if (t.flags[i]) out.push("if");
    if (!t.flags[i]) out.push("not");
    if (t.flags[i] && t.flags.length > 2) out.push("and");
    if (t.flags[i] || i > 100) out.push("or");
    out.push(t.flags[i] ? "yes" : "no");
    if (t.rows[i]) out.push("row" + t.rows[i].length);
    if (t.rows[0][i]) out.push("n" + t.rows[0][i]);
    if (texts[i]) out.push("s" + texts[i].length);
    out.push(texts[i] || "none");
    out.push(texts[i] ?? "gone");
    if (maybe[i]) out.push("m" + maybe[i]);
    out.push(t.nodes[i]?.name ?? "nobody");
    if (t.nodes[i]) out.push("node");
    out.push(typeof t.flags[i], typeof texts[i]);
    return name + " " + out.join(",");
}
function run(xs, from) {
    let i = from;
    while(xs[i])i++;
    return i;
}
function back(xs, from) {
    let i = from;
    while(xs[i])i--;
    return i;
}
function written(xs, empty) {
    let s = "";
    if (xs[0]) s += "0";
    if (xs[3]) s += "3";
    if (xs[4]) s += "4";
    if (empty[0]) s += "e";
    if (!empty[0]) s += "n";
    return s + (xs[1] || 7) + (empty[1] || 8);
}
function byHand(xs, i) {
    const seen = [];
    if (i >= 0 && i < xs.length && xs[i]) seen.push("read" + xs[i]);
    if (i >= 0 && i < xs.length && xs.pop() !== undefined && xs[i] === undefined) seen.push("popped");
    if (i < xs.length && i >= 0 && xs[i]) seen.push("still" + xs[i]);
    return seen.join(",") + xs.length;
}
function others(a, b, i) {
    let s = "";
    if (i >= 0 && i < a.length && b[i]) s += "b" + b[i];
    if (a[i] && a[i + 1]) s += "two";
    if (a[i] && b[i]) s += "both";
    if (a[i] || b[i]) s += "one";
    return s;
}
function main() {
    const t = new Table();
    const texts = [
        "",
        "x",
        "yz"
    ];
    const maybe = [
        null,
        "p",
        ""
    ];
    for (const i of INDEXES){
        console.log(forms(String(i), i, t, texts, maybe));
    }
    console.log(run([
        1,
        2,
        0,
        4
    ], 0), run([
        1,
        2,
        3
    ], 0), run([], 0), run([
        1
    ], 5), back([
        1,
        2,
        3
    ], 2));
    console.log(written([
        1,
        0,
        2,
        5
    ], []));
    console.log(byHand([
        4,
        5,
        6
    ], 2), byHand([
        4,
        5,
        6
    ], 1), byHand([
        4
    ], 0), byHand([], 0), byHand([
        1
    ], -1));
    console.log(others([
        1,
        1
    ], [
        1,
        0,
        3
    ], 0), others([
        1,
        1
    ], [
        1,
        0,
        3
    ], 1), others([
        1
    ], [
        0,
        1
    ], 1), others([], [
        2
    ], 0));
    const log = [];
    const p = new Proxy([
        1,
        0,
        3
    ], {
        get (target, key, receiver) {
            log.push(String(key));
            if (key === "length") return 10;
            return Reflect.get(target, key, receiver);
        }
    });
    let found = "";
    for(let i = -1; i < 5; i++){
        if (p[i]) found += i;
    }
    console.log(found, log.filter((k)=>k !== "length").join(" "));
    let turn = 0;
    const holder = new Proxy({
        xs: [
            1,
            2,
            3
        ]
    }, {
        get (target, key, receiver) {
            if (key === "xs") return turn++ % 2 === 0 ? [
                1,
                2,
                3
            ] : [
                9
            ];
            return Reflect.get(target, key, receiver);
        }
    });
    if (holder.xs[0]) found += "h";
    console.log(found);
}
main();
