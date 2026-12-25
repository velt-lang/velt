const U = Symbol("u");
const NOTE = Symbol("note");
const G = Symbol.for("g");
const W = Symbol("w");
class Tagged {
    kind = "t";
    [NOTE] = [
        "n"
    ];
    get [G]() {
        return 4;
    }
}
const m = {
    id: 1,
    [U]: "x"
};
const none = {
    id: 2
};
const log = [];
const logged = {
    get (t, k) {
        log.push("get " + String(k));
        return Reflect.get(t, k);
    },
    has (t, k) {
        log.push("has " + String(k));
        return Reflect.has(t, k);
    }
};
const p = new Proxy(m, logged);
const c = {
    ...p,
    more: 1
};
console.log(c[U], c.id, c.more, log.join());
const e = {
    ...new Proxy(none, {})
};
console.log(e[U], U in e, e.id);
const deep = {
    ...new Proxy(new Proxy(new Tagged(), {}), {})
};
console.log(deep[NOTE], G in deep, NOTE in deep, deep.kind);
const some = new Proxy(m, {
    ownKeys: ()=>[
            "id"
        ]
});
console.log(U in {
    ...some
}, {
    ...some
}.id);
const keys = new Proxy(m, {
    ownKeys: ()=>[
            U,
            "id"
        ],
    getOwnPropertyDescriptor: (t, k)=>({
            value: 1,
            enumerable: k === U,
            configurable: true
        })
});
const listed = {
    ...keys
};
console.log(listed[U], "id" in listed);
const hidden = new Proxy(m, {
    getOwnPropertyDescriptor: (t, k)=>({
            value: 1,
            enumerable: k !== U,
            configurable: true
        })
});
console.log(U in {
    ...hidden
}, {
    ...hidden
}.id);
const { id, ...r1 } = m;
console.log(id, r1[U], Object.keys(r1));
const { [U]: u, ...r2 } = m;
console.log(u, U in r2, r2);
log.length = 0;
const { id: i3, ...r3 } = p;
console.log(i3, r3[U], log.join());
const rec = {
    z: 1,
    y: 2
};
rec[W] = 5;
rec[NOTE] = 6;
const { z, ...r4 } = rec;
console.log(z, r4[W], r4[NOTE], r4.y);
const { [NOTE]: note, ...r5 } = rec;
console.log(note, NOTE in r5, r5[W], r5.z);
const { [W]: w, ...r6 } = new Proxy(rec, {});
console.log(w, W in r6, r6[NOTE], r6.y);
const { kind, ...r7 } = new Tagged();
console.log(kind, r7[NOTE], G in r7);
function param({ id, ...rest }) {
    return `${id} ${rest[U]}`;
}
console.log(param(m), param(p), param(none));
const [{ id: i8, ...r8 }] = [
    m,
    none
];
console.log(i8, r8[U]);
let r9;
({ id: r9, ...r9 } = m);
console.log(r9[U]);
const { a, ...plain } = {
    a: 1,
    b: {
        c: 2
    }
};
console.log(plain, a);
