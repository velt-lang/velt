const sy = Symbol("q");
console.log(typeof sy);
const words = [
    "the",
    "qu" + "ick",
    "a longer text than fits " + 1
];
const r = {};
for(let i = 0; i < 9; i++){
    const w = words[i % 3];
    if (i < 3) {
        r[w] = 0;
    }
    r[w] += 1;
}
console.log(r, words);
for(let i = 0; i < 9; i++){
    const w = words[i % 3];
    if (r[w] === undefined) {
        r[w] = 0;
    }
    r[w] += 1;
    r[w] += 1;
}
console.log(r, words);
for (const w of words){
    r[w] = (r[w] ?? 0) + 1;
    r[w] ??= 5;
    r[w] ||= 7;
    r[w]++;
    r[w] = r[w];
}
console.log(r, words);
function count(ws) {
    const c = {};
    for(let i = 0; i < ws.length; i++){
        const w = ws[i];
        if (!(w in c)) {
            c[w] = 1;
        } else {
            c[w] = c[w] + 1;
        }
    }
    return c;
}
const ws = [
    ...words,
    ...words,
    5,
    "5",
    null
];
console.log(count(ws), ws);
function put(k) {
    const m = {};
    m[k] = k;
    const same = k;
    m[same] = [
        k,
        same
    ];
    console.log(m, k);
    delete m[k];
    console.log(m, k in m);
}
put(words[1]);
put("x" + 1);
put(words[2]);
console.log(words);
const o = {
    k: words[2]
};
for(let i = 0; i < 3; i++){
    r[o.k] = i;
    const k = o.k;
    r[k] = i + 1;
    r[k] = r[k] + i;
}
console.log(r, o, words);
const s = {};
for (const w of words){
    const v = w;
    s[v] = v;
    s[w] = s[v] + "!";
}
console.log(s, words);
