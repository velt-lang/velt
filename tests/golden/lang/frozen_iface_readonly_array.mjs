// The Node twin of tests/golden/lang/frozen_iface_readonly_array.velt.
function rename(c) {
    try {
        c.name = "given";
        return "written " + c.name;
    } catch (e) {
        return e.message;
    }
}
function made() {
    return Object.freeze({
        list: [
            4
        ],
        name: "made"
    });
}
const literal = Object.freeze({
    list: [
        1,
        2
    ],
    name: "n"
});
console.log(rename(literal), Object.isFrozen(literal), literal.name);
const later = {
    list: [
        1
    ],
    name: "later"
};
console.log(rename(later), Object.isFrozen(later));
Object.freeze(later);
console.log(rename(later), Object.isFrozen(later), later.name);
const source = {
    list: [
        5
    ],
    name: "source"
};
const typed = Object.freeze(source);
console.log(rename(typed), rename(made()), rename(Object.freeze({
    list: [],
    name: "argument"
})));
const named = Object.freeze({
    tags: [
        "a"
    ],
    id: 1
});
try {
    named.id = 2;
    console.log("written", named.id);
} catch (e) {
    console.log(e.message, named.id);
}
try {
    named.more = [
        1
    ];
    console.log("written", named.more);
} catch (e) {
    console.log(e.message, named.more);
}
const outer = Object.freeze({
    inner: Object.freeze({
        list: [
            1
        ],
        name: "in"
    }),
    label: "out"
});
console.log(rename(outer.inner), Object.isFrozen(outer), Object.isFrozen(outer.inner));
const open = Object.freeze({
    inner: {
        list: [
            1
        ],
        name: "in"
    },
    label: "out"
});
console.log(rename(open.inner), Object.isFrozen(open), Object.isFrozen(open.inner));
const held = literal;
try {
    held.name = "any";
    console.log("written", held.name);
} catch (e) {
    console.log(e.message, held.name);
}
const free = {
    list: [
        1
    ],
    name: "free"
};
free.name = "any";
console.log(free.name, literal, named, outer);
const deep = Object.freeze({
    a: Object.freeze({
        b: Object.freeze({
            c: [
                "x"
            ],
            d: 1
        }),
        e: [
            [
                1
            ]
        ]
    }),
    f: "f"
});
try {
    deep.f = "z";
    console.log("written", deep.f);
} catch (e) {
    console.log(e.message);
}
try {
    deep.a.b.d = 2;
    console.log("written", deep.a.b.d);
} catch (e) {
    console.log(e.message);
}
const box = Object.freeze({
    xs: [
        1
    ],
    n: 1
});
try {
    box.n = 2;
    console.log("written", box.n);
} catch (e) {
    console.log(e.message);
}
const texts = {
    xs: [
        "a"
    ],
    n: 1
};
texts.n = 3;
const list = [
    Object.freeze({
        xs: [
            1
        ],
        n: 1
    }),
    {
        xs: [],
        n: 2
    }
];
let refused = 0;
for (const x of list){
    try {
        x.n = 9;
    } catch (e) {
        refused++;
    }
}
console.log(texts.n, refused, list, Object.isFrozen(deep.a.b), Object.isFrozen(texts));
