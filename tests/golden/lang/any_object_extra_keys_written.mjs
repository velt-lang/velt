// `JSON.stringify` and `console.log` write the keys an object converted from `any` has that its
// type lacks, in the source's order, as Node's object has them (#5360): of the typed value, in what
// holds it, through a generic, indented, with a list of keys and with a replacer.

const make = ()=>{
    const s = {};
    s.d = 1;
    s.head = "h";
    s.more = {
        z: [
            1,
            2
        ]
    };
    return s;
};
const slots = make();
const outer = {
    slots,
    list: [
        make(),
        {
            d: 2
        }
    ]
};
const generic = (x)=>JSON.stringify(x);
console.log(JSON.stringify(slots), generic(slots));
console.log(JSON.stringify(outer));
console.log(JSON.stringify([
    slots
], null, 2));
console.log(JSON.stringify(slots, [
    "head",
    "d",
    "z"
]));
console.log(JSON.stringify(slots, (k, v)=>k === "head" ? undefined : v));
console.log(slots);
console.log("in", [
    slots
], {
    slots
}, new Map([
    [
        "k",
        slots
    ]
]));
console.log({
    a: {
        b: {
            slots
        }
    }
});
console.log(outer);
class Own {
    toJSON(key) {
        return {
            key,
            own: true
        };
    }
}
class Source {
    d = 1;
    plain = "p";
    get twice() {
        return 2;
    }
}
const odd = {};
odd.own = new Own();
odd.f = ()=>1;
odd.u = undefined;
odd["3"] = "three";
odd["a b"] = null;
const oddSlots = odd;
console.log(JSON.stringify(oddSlots));
console.log(JSON.stringify(new Source()));
const w = slots;
w.added = [
    1
];
w.head = "changed";
delete w.more;
console.log(JSON.stringify(slots), slots);
const fresh = {};
const f = fresh;
f.only = true;
console.log(JSON.stringify(fresh), fresh);
delete f.only;
console.log(JSON.stringify(fresh), fresh);
const ring = {};
ring.d = 1;
const ringSlots = ring;
ring.self = ringSlots;
try {
    console.log(JSON.stringify(ringSlots));
} catch (e) {
    console.log(e.message.split("\n")[0]);
}
