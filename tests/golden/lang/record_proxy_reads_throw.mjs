// Node twin of record_proxy_reads_throw.velt.
function split(props) {
    let n = 0;
    if (props.a != null) {
        n += props.a;
    }
    if (props.b != null) {
        n += props.b;
    }
    if (props.c != null) {
        n += props.c;
    }
    return n;
}
function by(props, k) {
    return props[k];
}
function any2(props, k) {
    return props[k];
}
function make(bad) {
    return new Proxy({
        a: 1,
        b: 2
    }, {
        get (t, k) {
            if (bad && k === "b") {
                throw new RangeError("trap " + String(k));
            }
            return t[k];
        }
    });
}
function raise(x) {
    throw x;
}
const S = Symbol("s");
let reads = 0;
function counted() {
    return new Proxy({
        a: 1
    }, {
        get (t, k) {
            reads++;
            if (k === "bad") {
                throw new RangeError("read " + String(k));
            }
            return t[k];
        }
    });
}
function inner(props, names) {
    const own = names.map((n)=>n + "!");
    try {
        return own.join() + props.a + props.bad;
    } finally{
        console.log("finally", own.length);
    }
}
function outer(props) {
    const label = [
        "o",
        "p"
    ].join("-");
    return label + inner(props, [
        label,
        "q"
    ]);
}
function key() {
    console.log("key");
    return "bad";
}
function main() {
    const c = counted();
    try {
        console.log(outer(c));
    } catch (e) {
        console.log(e.message, reads);
    }
    try {
        console.log(c[key()]);
    } catch (e) {
        console.log(e.message, reads);
    }
    const own = {
        a: 1,
        b: 2,
        get c () {
            throw new TypeError("getter c");
        }
    };
    console.log(split({
        a: 1,
        b: 2,
        c: 3
    }), split(make(false)));
    try {
        console.log(split(own));
    } catch (e) {
        console.log(e.message);
    }
    try {
        console.log(split(make(true)));
    } catch (e) {
        console.log(e.message, e instanceof RangeError);
    }
    const p = make(true);
    for (const k of [
        "a",
        "b",
        "z"
    ]){
        try {
            console.log(by(p, k));
        } catch (e) {
            console.log("keyed", e.message);
        }
        try {
            console.log(any2(p, k));
        } catch (e) {
            console.log("any", e.message);
        }
    }
    const q = new Proxy({}, {
        get () {
            return raise("text");
        }
    });
    const r = q;
    try {
        console.log(r.x);
    } catch (e) {
        console.log(typeof e, e);
    }
    try {
        console.log(r[S]);
    } catch (e) {
        console.log("symbol", e);
    }
}
main();
