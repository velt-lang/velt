// Node twin of type_alias_deep.velt.
const all = [];
all.push({
    f: (x)=>x
});
const inner = all[0].f?.({
    f: (x)=>x
});
console.log(all.length, all[0].f !== undefined, inner?.f !== undefined);
const p = {
    a: {
        a: {
            a: 1
        }
    }
};
function deep(p) {
    return p === null ? "none" : typeof p.a;
}
console.log(p.a.a.a, p.b === undefined, deep(null));
const base = {
    field1: 1,
    field2: "two",
    hover: {
        field3: 3
    },
    with: (s)=>({
            ...s,
            field4: "four"
        })
};
const props = {
    style: base,
    children: [
        {
            map: new Map()
        }
    ],
    map: new Map([
        [
            "a",
            base
        ]
    ])
};
const made = props.map.get("a")?.with?.({
    field5: 5
});
console.log(made?.field5, made?.field4, props.children?.length, props.style?.hover?.field3);
const any = props;
console.log(any.style.field2, any.map.size, any.style === base);
