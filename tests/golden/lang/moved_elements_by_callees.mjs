// Node twin of tests/golden/lang/moved_elements_by_callees.velt.
class Tokens {
    items;
    n = 0;
    constructor(q){
        this.items = q;
    }
    peek() {
        this.n++;
        return this.items.length;
    }
    advance() {
        this.items.shift();
    }
    indirect() {
        this.advance();
    }
    get first() {
        return this.items.length;
    }
}
function reads(q) {
    return q.map((x)=>x === null ? 0 : x.length).reduce((a, b)=>a + b, 0);
}
function byArg(q, f) {
    f(q);
}
function viaParam(q) {
    [
        1
    ].forEach((x)=>{
        q.shift();
    });
}
const mover = (q)=>{
    q.shift();
};
let swapLater = (q)=>{
    void q.length;
};
const table = {
    run: (q)=>{
        q.reverse();
    }
};
function deep(q) {
    return deeper(q);
}
function deeper(q) {
    if (q.length > 50) {
        return deep(q);
    }
    mover(q);
    return 1;
}
function named(q) {
    [
        q
    ].forEach(mover);
}
function dflt(q, n = q.splice(0, 1).length) {
    void n;
}
function show(k, f) {
    try {
        console.log(k, f());
    } catch (e) {
        console.log(k, "threw");
    }
}
const mk = ()=>[
        "a string that is long enough",
        null,
        "c"
    ];
function tryReads() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    reads(q);
    const v = q[0];
    return [
        v,
        v.length
    ];
}
show("reads", tryReads);
function tryPeek() {
    const t = new Tokens(mk());
    if (t.items[0] === null) {
        return "x";
    }
    t.peek();
    const v = t.items[0];
    return [
        v,
        v.length,
        t.n
    ];
}
show("peek", tryPeek);
function tryAdvance() {
    const t = new Tokens(mk());
    if (t.items[0] === null) {
        return "x";
    }
    t.advance();
    const v = t.items[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("advance", tryAdvance);
function tryIndirect() {
    const t = new Tokens(mk());
    if (t.items[0] === null) {
        return "x";
    }
    t.indirect();
    const v = t.items[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("indirect", tryIndirect);
function tryByArg() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    byArg(q, mover);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("byArg", tryByArg);
function tryViaParam() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    viaParam(q);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("viaParam", tryViaParam);
function tryDeep() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    deep(q);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("deep", tryDeep);
function tryNamed() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    named(q);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("named", tryNamed);
function tryDflt() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    dflt(q);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("dflt", tryDflt);
function tryTable() {
    const q = [
        "a string that is long enough",
        null
    ];
    if (q[0] === null) {
        return "x";
    }
    table.run(q);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("table", tryTable);
swapLater = (q)=>{
    q[0] = null;
};
function tryLater() {
    const q = mk();
    if (q[0] === null) {
        return "x";
    }
    swapLater(q);
    const v = q[0];
    console.log({
        v
    }, [
        v,
        "z"
    ]);
    return 1;
}
show("later", tryLater);
