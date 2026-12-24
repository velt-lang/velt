const a = {
    k: "a",
    match: (a)=>a.p?.() ?? a.q?.(4)
};
const d = a;
console.log(d.match({
    p: ()=>"x"
}));
console.log(d.match({
    q: (n)=>n * 2
}));
console.log(d.match({
    p: ()=>[
            1,
            2
        ]
})?.length);
console.log(d.match({}));
const b = {
    k: "b",
    match: (a)=>a.p()
};
const c = b;
console.log(c.k, c.match({
    p: ()=>"y"
}), c.match({
    p: ()=>7
}) + 1);
