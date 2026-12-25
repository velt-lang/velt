const s = {
    x: 1
};
const v = [
    {
        ...s,
        a: 1
    }
];
console.log(v);
const w = [
    {
        a: 1,
        ...s
    },
    {
        ...s,
        a: 2
    },
    {
        a: 3
    },
    {
        ...s,
        a: 4,
        b: 5
    }
];
console.log(w, JSON.stringify(w));
const one = {
    ...s,
    a: 1
};
console.log(one);
const f = {
    t: {
        ...s,
        a: 1
    },
    l: [
        {
            ...s,
            a: 2
        }
    ]
};
console.log(f);
const c = [
    w.length > 1 ? {
        ...s,
        a: 7
    } : {
        a: 0
    }
];
console.log(c);
const inner = {
    z: true
};
const have = {
    k: 0,
    o: {
        d: 0
    }
};
const vs = [
    have,
    {
        k: 1,
        o: {
            ...inner,
            d: 2
        }
    },
    {
        k: 2,
        o: {
            d: 3
        }
    },
    {
        k: 3,
        o: {
            d: 1
        },
        l: [
            {
                ...inner,
                d: 5
            },
            {
                d: 6
            }
        ]
    }
];
vs.push(have, {
    k: 9,
    o: {
        d: 9
    }
});
console.log(JSON.stringify(vs), vs.length);
const two = {
    p: {
        k: 1,
        o: {
            d: 1,
            ...inner
        }
    },
    q: have
};
two.q.k = 7;
console.log(two, have.k);
