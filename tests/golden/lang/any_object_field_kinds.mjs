// The Node twin of any_object_field_kinds.velt.
function make() {
    return {
        v: 1,
        more: true,
        by: {
            k: {
                a: 1,
                b: 2
            }
        },
        counts: {
            x: 1
        },
        at: [
            1,
            "a"
        ],
        pair: [
            {
                a: 1,
                b: 2
            },
            "p"
        ],
        list: [
            "p",
            "q"
        ],
        on: (x)=>x + 1,
        seen: new Map([
            [
                "m",
                1
            ]
        ]),
        when: new Date(5)
    };
}
function change(s) {
    s.v++;
    s.by["k"].a = 10;
    s.counts["x"] += 5;
    s.at[0] = 7;
    s.pair[0].a = 20;
    s.seen.set("n", 2);
}
const cast = make();
const shape = cast;
change(shape);
cast.v = 9;
console.log(JSON.stringify(cast), cast.seen.size);
console.log(shape.v, shape.on(1), shape.list.length, shape.when.getTime(), shape.pair[0].a);
const given = make();
const seen = given;
change(seen);
change(given);
console.log(JSON.stringify(given), given.seen.size, seen.v);
const table = {
    k: {
        a: 1,
        b: 2
    },
    l: {
        a: 3,
        b: 4
    }
};
const parts = table;
parts["k"].a = 5;
const l = parts["l"];
l.a += 1;
console.log(JSON.stringify(table));
const source = {
    v: "old",
    list: [
        "old"
    ]
};
const view = source;
source.v = "new";
view.list = [
    "new"
];
console.log(view.v, source.list);
