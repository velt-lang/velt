// Node twin of nullish_copy_cleared.velt: prints nullish_copy_cleared.out.
function clear(xs, to) {
    xs[0] = to;
}
const xs = [
    {
        tags: [
            "a"
        ],
        next: null
    }
];
if (xs[0] !== undefined) {
    clear(xs, undefined);
    const s = xs[0];
    console.log(s?.next);
    console.log((s?.next ?? s)?.tags);
    console.log((s?.next || s)?.tags);
}
const ys = [
    {
        tags: [
            "b"
        ],
        next: null
    }
];
if (ys[0] !== null) {
    const k = ys[0];
    console.log((k?.next ?? k)?.tags);
    clear(ys, null);
    const s = ys[0];
    console.log((s?.next ?? s)?.tags, (s?.next ?? s)?.tags.length);
}
