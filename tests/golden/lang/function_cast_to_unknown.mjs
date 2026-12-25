function define(o) {
    return {
        ...o.authorize ? {
            authorize: o.authorize
        } : {},
        ...o.codec ? {
            codec: o.codec
        } : {}
    };
}
const older = (p, op)=>p !== null && p.id > 5 && op.fn === "f";
const c = define({
    authorize: older,
    codec: {
        encode: (p)=>String(p.id),
        decode: (s)=>s === "" ? null : {
                id: Number(s)
            }
    }
});
if (typeof c.authorize === "function") {
    console.log(c.authorize({
        id: 7
    }, {
        fn: "f"
    }), c.authorize(null, {
        fn: "f"
    }));
}
console.log(c.codec?.encode({
    id: 3
}), c.codec?.decode("4"), c.codec?.decode(""));
console.log(Object.keys(define({})).length);
const nobody = async (p)=>p === null;
const both = [
    older,
    nobody
];
const all = both;
console.log(all.length, all[0]({
    id: 9
}, {
    fn: "f"
}), await all[1](null, {
    fn: ""
}));
const listed = define({
    authorize: both
});
console.log(Array.isArray(listed.authorize), both.length, both[0]({
    id: 6
}, {
    fn: "f"
}));
function kept(p) {
    return p;
}
const k = kept(older);
console.log(k?.({
    id: 6
}, {
    fn: "f"
}), kept(undefined) === undefined);
const add = (a, b)=>a + b;
const sum = add;
console.log(sum("a", 1));
const fails = (p)=>{
    throw new RangeError("no " + p.id);
};
const failing = fails;
try {
    failing({
        id: 3
    });
} catch (e) {
    console.log(String(e));
}
