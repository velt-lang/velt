const log = [];
function after(name, steps, ok) {
    let p = Promise.resolve(name);
    for(let i = 0; i < steps; i++){
        p = p.then((x)=>x);
    }
    return p.then((x)=>{
        log.push("s" + x);
        if (!ok) {
            throw new Error(x);
        }
        return x;
    });
}
async function ticks(n) {
    for(let i = 0; i < n; i++){
        await null;
        log.push("t" + i);
    }
}
const names = (e)=>e.errors.map((x)=>x.message).join("");
await Promise.all([
    ticks(12),
    Promise.any([
        after("a", 1, false),
        after("b", 3, false)
    ]).catch((e)=>{
        log.push("none " + names(e));
    }),
    Promise.any([
        after("c", 2, false),
        after("d", 1, true)
    ]).then((x)=>{
        log.push("first " + x);
    }),
    Promise.any([
        after("e", 4, true),
        after("f", 4, true)
    ]).then((x)=>{
        log.push("first " + x);
    }),
    Promise.any([]).then((x)=>{
        log.push("no");
    }, ()=>{
        log.push("empty");
    })
]);
console.log(log.join(" "));
