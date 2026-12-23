// What a generic body does with `props: P & { extra?: string }`: destructure, spread, `in`,
// `Object.keys`, `JSON.stringify`, `as any`, write (also `undefined`), return. Expected output:
// Node's.
function d2(props) {
    const { extra, n } = props;
    return `${extra} ${n}`;
}
function sp(props) {
    return { ...props };
}
function has(props) {
    return "extra" in props;
}
function keys(props) {
    return Object.keys(props);
}
function js(props) {
    return JSON.stringify(props);
}
function asAny(props) {
    return props.extra;
}
function wr(props) {
    props.extra = "written";
    const r = props.extra;
    props.extra = undefined;
    return r + "," + props.extra;
}
function inc(props) {
    props.n = (props.n ?? 0) + 1;
    return props.n ?? -7;
}
function ret(props) {
    props.extra ??= "ret";
    return props;
}
function len(props) {
    if (props.extra) {
        return props.extra.length;
    }
    return props.extra?.length;
}
console.log(d2({ size: 1, n: 2 }), d2({ size: 1, n: 2, extra: "e" }));
console.log(sp({ size: 1 }), sp({ size: 1, extra: "e" }), sp({ size: 1, extra: undefined }));
console.log(has({ size: 1 }), has({ size: 1, extra: "e" }), has({ size: 1, extra: undefined }));
console.log(keys({ size: 1 }), keys({ size: 1, extra: "e" }), js({ size: 1 }), js({ size: 1, extra: "e" }));
console.log(asAny({ size: 1 }), asAny({ size: 1, extra: "e" }));
const o = { size: 1 };
console.log(wr(o), o, "extra" in o);
const c = { size: 1 };
console.log(inc(c), inc(c), c.n);
const r = ret({ size: 4 });
console.log(r.extra, r.size, len({ size: 1 }), len({ size: 1, extra: "four" }));
function run(props) {
    return (props.onClick?.(3) ?? "no") + (props.items?.join("-") ?? "x") + (props.items?.[0] ?? "y");
}
console.log(run({ s: 1, onClick: (n) => "c" + n, items: ["p", "q"] }), run({ s: 1 }));
let total = 0;
function each(props) {
    props.onEach?.(props.p);
}
each({
    v: 1,
    p: { v: 4 },
    onEach: (p) => {
        total += p.v;
    },
});
console.log(total);
function hoc(inner) {
    return (p) => `<${p.key ?? "-"}>${inner(p)}${p.children ?? ""}`;
}
const Btn = ({ label, children }) => `${label}:${children}`;
const W = hoc(Btn);
console.log(W({ label: "l" }), W({ label: "l", children: "c", key: 0 }));
function kids(xs) {
    return xs.map((x) => x.children);
}
console.log(kids([{ a: 1 }, { a: 2, children: "z" }]));
function count(props) {
    if (props.extra) {
        return props.extra.length;
    }
    return 0;
}
console.log(count({ s: 1, extra: "abc" }));
