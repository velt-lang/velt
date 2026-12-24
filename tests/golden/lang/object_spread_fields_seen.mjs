// Node twin of tests/golden/lang/object_spread_fields_seen.velt.
const known = {
    a: 1
};
const n = {
    b: 3
};
const c = [
    1
].length > 0;
console.log(JSON.stringify([
    known,
    c ? {
        a: 2,
        ...n
    } : known
]));
console.log(JSON.stringify([
    {
        x: known
    },
    {
        x: {
            a: 2,
            ...n
        }
    }
]));
const held = [
    [
        known
    ],
    [
        {
            a: 4,
            ...n
        }
    ]
];
console.log(held[1][0].b);
