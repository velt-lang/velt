const v = "p";
const five = 5;
const nothing = null;
const none = undefined;
const list = [
    1,
    [
        2,
        null
    ],
    "k"
];
const object = {
    a: 1
};
const on = v === "p";
const off = !on;
const maybe = on ? null : "q";
const count = on ? undefined : 2;
class Money {
    n;
    constructor(n){
        this.n = n;
    }
    toString() {
        return `$${this.n}`;
    }
}
const symbol = Symbol("s");
const broken = {
    toString: ()=>({}),
    valueOf: ()=>({})
};
const log = [];
function tick(s) {
    log.push(s);
    return s + log.length;
}
async function later(s) {
    await Promise.resolve();
    return tick(s);
}
function classes(kind, active) {
    return [
        "b",
        kind,
        active && "active"
    ].filter((x)=>x).join(" ");
}
function separated(sep, or) {
    return [
        "a",
        five,
        "c"
    ].join(sep) + " " + [
        v,
        "d"
    ].join(or);
}
function failed(which) {
    try {
        if (which === 0) {
            return [
                "a",
                symbol
            ].join();
        }
        if (which === 1) {
            return [
                "a",
                v
            ].join(symbol);
        }
        return which === 2 ? [
            "a",
            broken
        ].join() : [
            broken,
            "a"
        ].filter((x)=>x).join();
    } catch (e) {
        return `${e}`;
    }
}
function long(sep, or) {
    const w = "w";
    return [
        [
            "a",
            "b",
            "c",
            "d",
            "e",
            "f",
            "g",
            "h",
            "i",
            "j",
            "k",
            "l",
            "m",
            "n",
            "",
            on && "x",
            1
        ].filter(Boolean).join(sep),
        [
            "a",
            "b",
            "",
            w,
            "e",
            "f",
            "g",
            "h",
            "i",
            "j",
            "k",
            "l",
            "m",
            "n",
            "o",
            w,
            ""
        ].filter(Boolean).join(or),
        [
            "a",
            "b",
            "",
            w,
            "e",
            "f",
            "g",
            "h",
            "i",
            "j",
            "k",
            "l",
            "m",
            "n",
            "o",
            w,
            ""
        ].join(sep),
        [
            1,
            2,
            3,
            4,
            5,
            6,
            7,
            8,
            9,
            10,
            11,
            12,
            13,
            14,
            15,
            16,
            tick("t").length
        ].join(or),
        [
            "a",
            v,
            1,
            "b",
            v,
            0,
            "c",
            v,
            3,
            "",
            v,
            4,
            "e",
            v,
            5,
            "f",
            nothing
        ].join(undefined)
    ].join(" ");
}
async function main() {
    console.log([
        "x",
        v,
        "y"
    ].join(" "), [
        v
    ].join(), [
        "a"
    ].join(), [
        "a",
        "b"
    ].join("-"));
    console.log([
        five,
        nothing,
        none,
        list,
        object
    ].join("|"), [
        "x",
        [
            1,
            2
        ],
        "y"
    ].join("|"));
    console.log([
        "x",
        new Money(3),
        1
    ].join(), [
        new Money(4),
        new Money(5)
    ].join());
    console.log([
        "btn",
        v,
        on && "act",
        off && "no",
        nothing,
        "",
        five
    ].filter((x)=>x).join(" "));
    console.log([
        off && "no",
        nothing,
        v,
        "z"
    ].filter(Boolean).join(", "));
    console.log([
        nothing,
        off,
        ""
    ].filter(Boolean).join("+") === "", [
        "",
        "a"
    ].filter((s)=>s).join("+"));
    console.log([
        1,
        2.5,
        -0,
        NaN,
        1e21,
        true
    ].join("/"), [
        -0,
        NaN,
        "n"
    ].join("/"));
    console.log([
        maybe,
        count,
        "e"
    ].join("~"), [
        "a",
        on ? "b" : null,
        off ? 1 : undefined
    ].join());
    console.log(classes("k", true), classes(null, false), classes(0, true), classes("", true));
    console.log([
        tick("a"),
        tick("b"),
        five
    ].join(tick("-")), log.join());
    let n = 1;
    const bump = ()=>++n;
    console.log([
        n,
        bump(),
        n,
        "x"
    ].join(), [
        await later("w"),
        "m",
        await later("z")
    ].join(" "));
    let text = "old";
    const inside = {
        toString: ()=>text
    };
    const change = ()=>{
        text = "new";
        return "changed";
    };
    console.log([
        inside,
        change()
    ].join(" "));
    console.log(separated("+", ";"), separated(undefined), separated(0, ""), separated(null));
    console.log(failed(0), failed(1));
    console.log(failed(2), failed(3));
    const rest = [
        "r",
        "s"
    ];
    const kept = [
        "k",
        "l"
    ];
    console.log([
        "x",
        ...rest
    ].join(), [
        "x",
        ...rest,
        "y"
    ].filter((s)=>s !== "r").join());
    console.log(kept.join(), kept.length, [
        "x",
        "y"
    ].length, [
        "x",
        "yy"
    ].map((s)=>s.length).join());
    console.log([
        "",
        0,
        "u",
        1
    ].map((x)=>x).join(), [
        [
            "a",
            "b"
        ],
        [
            "c"
        ]
    ].join(";"));
    console.log([
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        10,
        11,
        12,
        13,
        14,
        15,
        16,
        17,
        18
    ].join(""));
    console.log([
        "a",
        v,
        1,
        "b",
        v,
        2,
        "c",
        v,
        3,
        "d",
        v,
        4,
        "e",
        v,
        5,
        "f",
        v,
        nothing,
        on
    ].join(" "));
    console.log([
        "a",
        v,
        1,
        "b",
        v,
        0,
        "c",
        v,
        3,
        "",
        v,
        4,
        "e",
        v,
        5,
        "f",
        v,
        nothing,
        off,
        on && "z"
    ].filter((x)=>x).join(" "));
    console.log(long(undefined, ";"), long("-"), long(0, ""), long({
        toString: ()=>"<o>"
    }));
    console.log([
        on ? "y" : 3,
        on && "act"
    ].join(undefined));
}
main();
