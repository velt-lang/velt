// Node twin of tests/golden/lang/json_stringify_layout_in_trap.velt.
class Id {
    n;
    constructor(n){
        this.n = n;
    }
    toJSON() {
        return "id" + this.n;
    }
}
const keys = [
    "b"
];
const listed = new Proxy({
    a: 1
}, {
    get (t, k) {
        return JSON.stringify({
            a: 1,
            b: 2
        }, [
            "a"
        ]);
    }
});
console.log(listed.a);
const spaced = new Proxy({
    a: 1
}, {
    get (t, k) {
        return JSON.stringify([
            1,
            2
        ], null, 1);
    },
    has (t, k) {
        return JSON.stringify({
            k: 1
        }, null, 2).length > 3;
    }
});
console.log(spaced.a, "x" in spaced);
const target = {
    a: 1,
    b: "two"
};
const typed = new Proxy(target, {
    get (t, k) {
        return JSON.stringify(t, keys) + String(k);
    }
});
console.log(typed.b);
const values = new Proxy({
    a: 1,
    b: [
        1,
        {
            a: 2,
            c: 3
        }
    ]
}, {
    get (t, k) {
        if (k === "whole") {
            return JSON.stringify(t, [
                "b",
                "a"
            ]);
        }
        if (k === "id") {
            return JSON.stringify({
                id: new Id(4),
                x: 1
            }, [
                "id"
            ]);
        }
        if (k === "getter") {
            return JSON.stringify({
                get g () {
                    return 5;
                },
                x: 1
            }, [
                "g"
            ]);
        }
        return JSON.stringify(t[k], null, "-");
    }
});
console.log(values.whole, values.id, values.getter, values.b);
const replaced = new Proxy({}, {
    get (t, k) {
        return JSON.stringify({
            a: 1,
            b: k
        }, (key, v)=>key === "a" ? v + 1 : v);
    }
});
console.log(replaced.good);
class Bad {
    toJSON() {
        throw new RangeError("no text");
    }
}
const throwing = new Proxy({}, {
    get (t, k) {
        return JSON.stringify({
            bad: new Bad(),
            a: 1
        }, k === "a" ? [
            "a"
        ] : [
            "bad"
        ]);
    }
});
console.log(throwing.a);
try {
    console.log(throwing.bad);
} catch (e) {
    console.log(e instanceof RangeError, e.message);
}
const outer = new Proxy({}, {
    get (t, k) {
        const inner = new Proxy({}, {
            get (u, l) {
                return JSON.stringify({
                    s: JSON.stringify({
                        a: 1,
                        z: 2
                    }, [
                        "z"
                    ]),
                    t: 1
                }, [
                    "s"
                ]);
            }
        });
        return JSON.stringify([
            inner.q
        ], null, 1);
    }
});
console.log(outer.q);
