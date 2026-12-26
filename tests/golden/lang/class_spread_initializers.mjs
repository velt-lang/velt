// Node twin of class_spread_initializers.velt.
class P {
    y = 2;
    s = 1;
}
class Q extends P {
    last = true;
}
const p = new Q();
const c = {
    ...p
};
const d = {
    ...new P()
};
const l = [
    {
        ...new P()
    },
    {
        in: {
            ...p
        }
    }
];
const as = Object.assign({}, new P());
class Ho {
    c = {
        ...new P()
    };
    d = {
        k: 1,
        ...p
    };
}
class St {
    static c = {
        ...new P()
    };
}
class In {
    m = new Map([
        [
            "a",
            {
                ...p
            }
        ]
    ]);
    f = ()=>({
            ...new P()
        });
}
function main() {
    console.log(c, d, l, as);
    console.log(new Ho(), new Ho().c, St.c, new In().m, new In().f());
    console.log(JSON.stringify(c), Object.entries(d), Object.values(d), Object.keys(St.c));
    c.y = 9;
    console.log(c, Object.entries({
        ...new P(),
        z: 3
    }));
    let t = 0;
    for (const v of Object.values({
        ...new P()
    })){
        t += v;
    }
    console.log(t);
}
main();
