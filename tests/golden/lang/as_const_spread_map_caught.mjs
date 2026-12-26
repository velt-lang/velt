function go(how) {
    return `${how.duration ?? 1} ${how.curve ?? "none"}`;
}
const ROUND = {
    duration: 1,
    curve: "linear"
};
const o = {
    run: (n)=>{
        if (n > 1) throw new TypeError("too many");
        return n;
    }
};
console.log(go({
    ...ROUND,
    duration: 4
}));
try {
    console.log([
        1,
        2
    ].map((n)=>o.run(n)));
} catch (e) {
    console.log("map", String(e));
}
