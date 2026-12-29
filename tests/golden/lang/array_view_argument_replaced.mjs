// An array given to a function that only reads it, while an argument after it puts another array in its
// place: the function reads the one it was given.
const any5 = new Proxy([
    4,
    5
], {});
function first(xs, i) {
    return xs[i];
}
function sum(xs, from) {
    let all = 0.0;
    for(let i = from; i < xs.length; i += 1){
        all += xs[i];
    }
    return all;
}
class Holder {
    xs = [
        1,
        2,
        3,
        4
    ];
    inner = {
        xs: [
            5,
            6,
            7
        ]
    };
    swap() {
        this.xs = [
            9
        ];
        return 0;
    }
    async later() {
        await null;
        this.xs = [
            10
        ];
        return 0;
    }
}
console.log(first(any5, 0), first([
    7,
    8
], 1));
const h = new Holder();
console.log(first(h.xs, h.swap()), h.xs[0]);
h.xs = [
    1,
    2,
    3,
    4
];
const swap = ()=>{
    h.xs = [
        11
    ];
    return 1;
};
console.log(sum(h.xs, swap()), h.xs[0]);
h.xs = [
    1,
    2,
    3,
    4
];
console.log(sum(h.xs, (()=>{
    h.xs = [
        12
    ];
    return 2;
})()), h.xs[0]);
h.xs = [
    1,
    2,
    3,
    4
];
console.log(sum(h.xs, await h.later()), h.xs[0]);
console.log(sum(h.inner.xs, (h.inner = {
    xs: [
        13
    ]
}, 1)), h.inner.xs[0]);
let own = [
    1,
    2,
    3
];
console.log(sum(own, (own = [
    14
], 1)), own[0]);
const lists = [
    [
        1,
        2
    ],
    [
        3,
        4
    ]
];
const drop = ()=>{
    lists.length = 0;
    return 0;
};
console.log(sum(lists[1], drop()), lists.length);
