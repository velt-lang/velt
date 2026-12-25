// Node twin of tests/golden/lang/moved_elements_through_values.velt.
class Shift {
    run(q) {
        q.shift();
    }
}
class Count {
    n = 0;
    run(q) {
        this.n += q.length;
    }
}
class Holder {
    items;
    constructor(items){
        this.items = items;
    }
    dropOne() {
        this.items.shift();
    }
    size() {
        return this.items.length;
    }
    give(q, v) {
        q[0] = v;
    }
}
class Lazy {
    q;
    constructor(q){
        this.q = q;
    }
    get rest() {
        this.q.shift();
        return this.q.length;
    }
}
const mk = ()=>[
        "a string that is long enough",
        null,
        "c"
    ];
const dropFirst = (q)=>{
    q.shift();
};
const steps = [
    dropFirst
];
const byKey = {
    drop: dropFirst
};
function choose(n) {
    return n > 0 ? dropFirst : (q)=>{};
}
function readRest(z) {
    return z.rest;
}
function each(xs, f) {
    f(xs);
}
function throughInterface(s) {
    const q = mk();
    if (q[0] !== null) {
        s.run(q);
        const v = q[0];
        console.log("interface", {
            v
        }, [
            v,
            "z"
        ]);
    }
}
function throughGeneric() {
    const h = new Holder(mk());
    if (h.items[0] !== null) {
        h.size();
        const w = h.items[0];
        console.log("size", {
            w
        }, w.length);
        h.dropOne();
        const v = h.items[0];
        console.log("dropOne", {
            v
        });
    }
    const q = mk();
    if (q[0] !== null) {
        h.give(q, null);
        const v = q[0];
        console.log("give", {
            v
        });
    }
}
function throughValue() {
    const q = mk();
    if (q[0] !== null) {
        const f = steps[0];
        f(q);
        const v = q[0];
        console.log("value", {
            v
        });
    }
}
function throughIndex() {
    const q = mk();
    if (q[0] !== null) {
        steps[0](q);
        const v = q[0];
        console.log("index", {
            v
        });
    }
}
function throughRecord(k) {
    const q = mk();
    if (q[0] !== null) {
        byKey[k](q);
        const v = q[0];
        console.log("record", {
            v
        });
    }
}
function throughResult() {
    const q = mk();
    if (q[0] !== null) {
        choose(1)(q);
        const v = q[0];
        console.log("result", {
            v
        });
    }
}
function throughAny() {
    const q = mk();
    const f = dropFirst;
    if (q[0] !== null) {
        f(q);
        const v = q[0];
        console.log("any", {
            v
        });
    }
}
function throughGenericFn() {
    const q = mk();
    if (q[0] !== null) {
        each(q, (xs)=>{
            xs.shift();
        });
        const v = q[0];
        console.log("generic function", {
            v
        });
    }
}
function throughGetter() {
    const z = new Lazy(mk());
    if (z.q[0] !== null) {
        readRest(z);
        const v = z.q[0];
        console.log("getter", {
            v
        });
    }
}
throughInterface(new Shift());
throughInterface(new Count());
throughGeneric();
throughValue();
throughIndex();
throughRecord("drop");
throughResult();
throughAny();
throughGenericFn();
throughGetter();
