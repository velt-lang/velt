const plain = {
    items: [
        1,
        2
    ]
};
const kept = plain;
plain.items.push(3);
console.log(kept.items.length);
kept.items.length = 1;
console.log(plain.items, kept.items === plain.items);
class Page {
    items = [
        1
    ];
    name = "p";
}
const page = new Page();
const held = page;
const shape = held;
page.items.push(2);
shape.name = "q";
console.log(shape.items.length, page.name, JSON.stringify(shape));
function cut(x) {
    x.items.length = 0;
}
cut(held);
console.log(page.items.length, shape.items.length);
page.items = [
    4,
    5,
    6
];
console.log(shape.items.length);
const nested = {
    kids: [
        "a"
    ],
    sub: {
        kids: [
            "b",
            "c"
        ]
    }
};
const tree = nested;
nested.kids.push("d");
nested.sub.kids.push("e");
console.log(tree.kids.length, tree.sub?.kids.length);
function cast(x) {
    return x;
}
const deep = {
    a: {
        items: [
            "x"
        ]
    }
};
const seen = cast(deep);
deep.a.items.push("y");
console.log(seen.a.items.length);
async function later(x) {
    await null;
    return x.items.length;
}
later(held).then((n)=>console.log(n));
page.items.push(7);
