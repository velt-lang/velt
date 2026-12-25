const src = (n)=>({
        x: "a" + n,
        d: n,
        y: [
            n,
            n + 1
        ]
    });
const list = [
    src(1),
    src(2),
    {
        d: 9
    }
];
let one = src(3);
const other = ()=>{
    list[0] = src(7);
    one = {
        q: "new"
    };
    return {
        w: 1
    };
};
const others = [
    {
        w: 5
    },
    src(4)
];
let at = 0;
const next = ()=>{
    list[at] = src(20 + at);
    return at++;
};
console.log({
    ...list[0],
    ...other()
});
console.log({
    ...one,
    ...other()
});
one = src(8);
console.log({
    ...one,
    ...other()
}, one);
for(let i = 0; i < 2; i++){
    console.log({
        ...list[i],
        ...others[next()]
    });
}
console.log({
    ...list[2],
    ...others[at * 3 % 2]
});
console.log(list, others);
