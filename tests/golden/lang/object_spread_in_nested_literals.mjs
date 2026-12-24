// Node twin of tests/golden/lang/object_spread_in_nested_literals.velt.
const known = {
    a: 1
};
const plain = {
    a: 1
};
const n = {
    b: 3
};
const c = [
    1
].length > 0;
const none = [
    1
].length > 1 ? known : null;
const some = c ? known : null;
const more = c ? n : null;
const show = (s)=>console.log(s);
show(JSON.stringify([
    known,
    c ? {
        a: 2,
        ...n
    } : {
        a: 3
    }
]));
show(JSON.stringify([
    known,
    c ? {
        a: 3
    } : {
        a: 2,
        ...n
    },
    {
        a: 9
    }
]));
show(JSON.stringify([
    known,
    !c ? {
        a: 3
    } : {
        a: 2,
        ...n
    }
]));
show(JSON.stringify([
    plain,
    c ? {
        a: 2,
        ...n
    } : {
        a: 3
    }
]));
show(JSON.stringify([
    ...[
        known
    ],
    c ? {
        a: 2,
        ...n
    } : {
        a: 3
    }
]));
show(JSON.stringify([
    known,
    more ? {
        a: 2,
        ...more
    } : {
        a: 3
    }
]));
show(JSON.stringify(c ? {
    a: 2,
    ...n
} : known) + JSON.stringify(c ? known : {
    a: 2,
    ...n
}));
show(JSON.stringify(!c ? {
    a: 2,
    ...n
} : {
    a: 3
}) + JSON.stringify(!c ? {
    a: 3
} : {
    a: 2,
    ...n
}));
show(JSON.stringify([
    1,
    2
].map((i)=>i > 1 ? {
        a: i,
        ...n
    } : known)));
show(JSON.stringify([
    {
        x: known
    },
    {
        x: {
            a: 2,
            ...n
        }
    }
]));
show(JSON.stringify([
    {
        x: {
            a: 2,
            ...n
        }
    },
    {
        x: known
    }
]));
show(JSON.stringify([
    {
        x: {
            y: known
        }
    },
    {
        x: {
            y: {
                a: 2,
                ...n
            }
        }
    }
]));
show(JSON.stringify([
    {
        x: known
    },
    {
        x: null
    },
    {
        x: {
            a: 2,
            ...n
        }
    }
]));
show(JSON.stringify([
    {
        x: known
    },
    {
        x: c ? {
            a: 2,
            ...n
        } : known
    }
]));
show(JSON.stringify([
    {
        x: known
    },
    c ? {
        x: {
            a: 2,
            ...n
        }
    } : {
        x: known
    }
]));
show(JSON.stringify([
    {
        x: known,
        k: 1
    },
    {
        k: 2,
        x: {
            ...n,
            a: 0
        }
    },
    {
        k: 3,
        x: {
            a: 5
        }
    }
]));
show(JSON.stringify(!c ? {
    x: known
} : {
    x: {
        a: 2,
        ...n
    }
}));
show(JSON.stringify([
    [
        known
    ],
    [
        {
            a: 2,
            ...n
        }
    ]
]));
show(JSON.stringify([
    {
        x: [
            known
        ]
    },
    {
        x: [
            {
                a: 2,
                ...n
            }
        ]
    }
]));
show(JSON.stringify(c ? [
    {
        a: 2,
        ...n
    }
] : [
    known
]) + JSON.stringify(!c ? [
    known
] : [
    {
        a: 2,
        ...n
    }
]));
show(JSON.stringify(none ?? {
    a: 2,
    ...n
}) + JSON.stringify(some ?? {
    a: 2,
    ...n
}));
show(JSON.stringify(none || {
    a: 2,
    ...n
}) + JSON.stringify([
    known,
    none ?? {
        a: 2,
        ...n
    }
]));
const u = {
    a: 2,
    ...n
};
const v = {
    ...known,
    a: 2
};
const w = c ? {
    a: 2,
    ...n
} : known;
const k = {
    kind: "b",
    ...{
        w: 3
    }
};
show(JSON.stringify(u) + JSON.stringify(v) + JSON.stringify(w) + JSON.stringify(k));
const rows = [
    {
        x: known
    },
    {
        x: {
            a: 2,
            ...n
        }
    }
];
for (const { x } of rows){
    show(String("b" in x ? x.b : x.a));
}
const one = c ? {
    a: 2,
    ...n
} : {
    a: 3
};
show(String(one.b) + String(one.a));
const list = [
    known,
    c ? {
        a: 2,
        ...n
    } : {
        a: 3
    }
];
list.push(known);
list.sort((p, q)=>q.a - p.a);
show(list.map((r)=>r.a).join());
const same = [
    {
        x: known
    },
    {
        x: {
            ...known,
            a: 5
        }
    }
];
same[1].x = known;
show(JSON.stringify(same));
