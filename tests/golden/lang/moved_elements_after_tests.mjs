// Node twin of tests/golden/lang/moved_elements_after_tests.velt.
function look(q) {
    return q.length;
}
function drop(q) {
    q.shift();
}
class Base {
    items = [
        "a",
        null
    ];
    adv() {
        this.items.shift();
    }
}
class Sub extends Base {
    go() {
        if (this.items[0] !== null) {
            super.adv();
            const v = this.items[0];
            console.log(v);
        }
    }
}
new Sub().go();
const g = (xs)=>{
    if (xs[0] !== null) {
        drop(xs);
        const v = xs[0];
        const o = {
            v
        };
        const p = {
            v: "zz"
        };
        console.log(p.v.length);
    }
};
try {
    g([
        "a",
        "b"
    ]);
} catch (e) {
    console.log("stop");
}
const h = (xs)=>{
    if (xs[0] !== null) {
        drop(xs);
        const v = xs[0];
        console.log(v);
    }
};
h([
    "a",
    null
]);
const k = (xs, ys)=>{
    if (xs[0] !== null) {
        drop(ys ?? xs);
        const v = xs[0];
        console.log(v);
    }
};
k([
    "a",
    null
]);
const mv = (xs)=>{
    const m = ()=>drop(xs);
    if (xs[0] !== null) {
        m();
        const v = xs[0];
        console.log(v);
    }
};
mv([
    "a",
    null
]);
const early = (xs)=>{
    if (xs[0] === null) {
        return;
    }
    drop(xs);
    const v = xs[0];
    console.log(v);
};
early([
    "a",
    null
]);
const again = (xs)=>{
    if (xs[0] !== null) {
        drop(xs);
        if (xs[0] !== null) {
            console.log("in");
        }
        const v = xs[0];
        console.log(v);
    }
};
again([
    "a",
    null,
    "c"
]);
const sum = (xs)=>{
    let t = 0;
    for(let i = 0; i < 3; i++){
        if (xs[0] !== null) {
            const p = xs[0];
            t += p.length;
        }
        t += look(xs);
    }
    return t;
};
console.log(sum([
    "ab",
    null
]));
