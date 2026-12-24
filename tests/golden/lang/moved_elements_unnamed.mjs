// Node twin of tests/golden/lang/moved_elements_unnamed.velt.
class H {
    items;
    constructor(items){
        this.items = items;
    }
    get step() {
        this.items.shift();
        return 1;
    }
    swap() {
        this.items &&= [
            null
        ];
    }
}
const mk = ()=>[
        "a string",
        null
    ];
function logical(q) {
    q.items &&= [
        null
    ];
}
function renamed(q) {
    const { step: k } = q;
    return k;
}
function keyed(q) {
    return q["step"];
}
function byKey(q, k) {
    return q[k];
}
function* g(q) {
    yield 1;
    q.shift();
    yield 2;
}
function drain(q, it) {
    for (const x of it){
        void x;
    }
}
function drainSpread(q, it) {
    return [
        ...it
    ].length;
}
function drainSet(q, it) {
    return new Set(it).size;
}
function drainPattern(q, it) {
    const [a, b] = it;
    return a;
}
function t1() {
    const h = new H(mk());
    if (h.items[0] !== null) {
        logical(h);
        const v = h.items[0];
        console.log("1", {
            v
        });
    }
}
function t2() {
    const h = new H(mk());
    if (h.items[0] !== null) {
        h.swap();
        const v = h.items[0];
        console.log("2", {
            v
        });
    }
}
function t3() {
    const h = new H(mk());
    if (h.items[0] !== null) {
        renamed(h);
        const v = h.items[0];
        console.log("3", {
            v
        });
    }
}
function t4() {
    const h = new H(mk());
    if (h.items[0] !== null) {
        keyed(h);
        const v = h.items[0];
        console.log("4", {
            v
        });
    }
}
function t5() {
    const h = new H(mk());
    if (h.items[0] !== null) {
        byKey(h, "step");
        const v = h.items[0];
        console.log("5", {
            v
        });
    }
}
function t6() {
    const q = mk();
    if (q[0] !== null) {
        drain(q, g(q));
        const v = q[0];
        console.log("6", {
            v
        });
    }
}
function t7() {
    const q = mk();
    if (q[0] !== null) {
        drainSpread(q, g(q));
        const v = q[0];
        console.log("7", {
            v
        });
    }
}
function t8() {
    const q = mk();
    if (q[0] !== null) {
        drainSet(q, g(q));
        const v = q[0];
        console.log("8", {
            v
        });
    }
}
function t9() {
    const q = mk();
    if (q[0] !== null) {
        drainPattern(q, g(q));
        const v = q[0];
        console.log("9", {
            v
        });
    }
}
function t10() {
    let ys = mk();
    const reset = (q)=>{
        ys = [
            null
        ];
    };
    if (ys[0] !== null) {
        reset(ys);
        const v = ys[0];
        console.log("10", {
            v
        });
    }
}
t1();
t2();
t3();
t4();
t5();
t6();
t7();
t8();
t9();
t10();
class P {
    q;
    constructor(q){
        this.q = q;
    }
    [Symbol.toPrimitive](hint) {
        this.q.shift();
        return 1;
    }
}
class D {
    q;
    constructor(q){
        this.q = q;
    }
    [Symbol.dispose]() {
        this.q.shift();
    }
}
function* shifts(q) {
    q.shift();
    yield 2;
}
function* outer(q) {
    yield* shifts(q);
}
function* over(q, it) {
    yield* it;
}
function inner(q, d) {
    // `using x = d;`, which Node 22 has not.
    try {
        void q.length;
    } finally {
        d[Symbol.dispose]();
    }
}
function t11() {
    const q = mk();
    const p = new P(q);
    const f = (z)=>`${p}`;
    if (q[0] !== null) {
        f(q);
        const v = q[0];
        console.log("11", {
            v
        });
    }
}
function t12() {
    const q = mk();
    const d = new D(q);
    if (q[0] !== null) {
        inner(q, d);
        const v = q[0];
        console.log("12", {
            v
        });
    }
}
function t13() {
    const q = mk();
    if (q[0] !== null) {
        for (const x of over(q, shifts(q))){
            void x;
        }
        const v = q[0];
        console.log("13", {
            v
        });
    }
}
t11();
t12();
t13();
