function join(fs) {
    return fs.map((f)=>String(f())).join(",");
}
function body() {
    const fs = [];
    for(let i = 0; i < 4; i++){
        fs.push(()=>i);
        if (i === 1) {
            i++;
        }
    }
    return join(fs);
}
function flags() {
    const jobs = [];
    const args = [
        "-o",
        "out",
        "in",
        "-v",
        "3"
    ];
    for(let i = 0; i < args.length; i++){
        if (args[i].startsWith("-")) {
            jobs.push(()=>`flag ${args[i - 1]}=${args[i]}`);
            i++;
        } else {
            jobs.push(()=>`file ${args[i]}`);
        }
    }
    return join(jobs);
}
async function tasks() {
    const log = [];
    const ps = [];
    for(let i = 0; i < 4; i++){
        ps.push((async ()=>{
            await Promise.resolve();
            log.push(`t${i}`);
        })());
        if (i === 1) {
            i++;
        }
    }
    await Promise.all(ps);
    return log.join();
}
function assigned() {
    const fs = [];
    for(let i = 0; i < 3; i++){
        fs.push(()=>{
            if (i < 9) {
                i++;
            }
            return i;
        });
    }
    for(let i = 0; i < 3; i++){
        fs.push(()=>{
            const g = ()=>{
                i += 10;
            };
            g();
            return i;
        });
        fs.push(()=>i);
    }
    return `${join(fs)} ${join(fs)}`;
}
function heads() {
    const fs = [];
    for(let i = 0, n = 0; n < 3;){
        fs.push(()=>i += 10);
        n++;
    }
    for(let i = 0; i < 3;){
        fs.push(()=>i);
        i++;
    }
    for(let i = 0, first = ()=>i; i < 3; i++){
        fs.push(first);
        fs.push(()=>i);
        if (i === 0) {
            i++;
        }
    }
    return `${join(fs)} ${join(fs)}`;
}
function jumps() {
    const fs = [];
    outer: for(let s = "a", i = 0; i < 6; i++, s += "b"){
        if (i === 1) {
            continue;
        }
        fs.push(()=>s + i);
        for(let k = 0; k < 3; k++){
            fs.push(()=>`${s}${i}${k}`);
            if (k === 1 && i === 3) {
                s += "c";
                continue outer;
            }
            k += i % 2;
        }
        if (i === 4) {
            break;
        }
    }
    return join(fs);
}
function values() {
    const fs = [];
    let first = {
        n: 0
    };
    for(let o = first, list = [
        0
    ], pair = [
        0,
        "p"
    ]; list.length < 4; list = [
        ...list,
        1
    ]){
        fs.push(()=>`${o.n}${list.length}${pair.join("")}`);
        o.n++;
        o = {
            n: list.length * 10
        };
        pair[0]++;
        pair = [
            pair[0],
            pair[1] + "q"
        ];
    }
    return `${join(fs)} ${first.n}`;
}
function* turns() {
    const fs = [];
    for(let i = 0; i < 6; i++){
        fs.push(()=>i);
        yield i;
        i += fs[0]();
    }
    yield Number(join(fs).replaceAll(",", ""));
}
function updates() {
    const fs = [];
    for(let [i, j] = [
        0,
        5
    ]; i < 3; i++, j--){
        fs.push(()=>`p${i}${j}`);
    }
    for(let { k, r: [a] } = {
        k: 0,
        r: [
            1,
            2
        ]
    }; k < 4; k++){
        fs.push(()=>`k${k}${a}`);
        if (k === 1) {
            k++;
        }
    }
    for(let j = 0; j < 4; j++){
        fs.push(()=>`j${j}`);
        for(let i = 0; i < 1; i++, j++){}
    }
    for(let i = 0; i < 3; fs.push(()=>`s${i}`), i++){}
    return join(fs);
}
console.log(body());
console.log(flags());
console.log(await tasks());
console.log(assigned());
console.log(heads());
console.log(jumps());
console.log(values());
console.log([
    ...turns()
].join());
console.log(updates());
