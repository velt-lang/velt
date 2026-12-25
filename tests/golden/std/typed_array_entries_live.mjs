// Node twin of typed_array_entries_live.velt.
function doubled(xs) {
    let t = "";
    for (const [i, x] of xs.entries()){
        if (i + 1 < xs.length) {
            xs[i + 1] = x * 2;
        }
        t += i + ":" + x + " ";
    }
    return t + xs.join();
}
console.log(doubled(new Uint8Array([
    1,
    2,
    3,
    4
])));
const views = [
    new Float64Array([
        1.5,
        2.5
    ]),
    new Float64Array([
        3.5
    ])
];
for (const [r, view] of views.entries()){
    for (const [i, x] of view.entries()){
        views[1][0] += x;
        if (r === 0) {
            views[0] = new Float64Array(5);
        }
        console.log(r, i, x);
    }
}
for (const [i, x] of new Int16Array([
    -1,
    2
]).entries()){
    console.log(i, x);
}
for (const [i, x] of new Uint32Array([
    4294967295
]).entries()){
    console.log(i, x);
}
for (const pair of new Int8Array([
    5,
    6
]).entries()){
    console.log(pair[0], pair[1], pair.length);
}
let maybe = new Uint16Array([
    7,
    8
]);
for (const [i, x] of maybe.entries()){
    if (maybe !== null) {
        maybe[1] = 9;
    }
    if (i === 1) {
        maybe = null;
    }
    console.log(i, x, maybe === null);
}
