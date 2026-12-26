// Node twin of fn_no_captures_tasks.velt: prints fn_no_captures_tasks.out.
const spawn = (task) => task;
class Maths {
    static twice(x) {
        return x * 2;
    }
}
function half(x) {
    return x / 2;
}
async function mixed(f, g) {
    let kept = [
        f,
        g
    ];
    for(let i = 0; i < 2000; i++){
        kept = [
            kept[1],
            kept[0]
        ];
    }
    return kept[0] === kept[1] && kept[0](2) === g(2);
}
async function inRecord(r) {
    let k = r["a"];
    for(let i = 0; i < 2000; i++){
        k = i % 2 === 0 ? r["b"] : r["a"];
    }
    return k === r["b"] && k(2) === r["a"](2);
}
async function inArray(fs) {
    let all = fs;
    for(let i = 0; i < 500; i++){
        all = [
            ...all.slice(1),
            all[0]
        ];
    }
    return all.every((f)=>f === fs[0]) && new Set(all).size === 1;
}
async function back(f) {
    return [
        f,
        f
    ];
}
async function run(f) {
    let right = 0;
    for(let r = 0; r < 20; r++){
        const tasks = [
            spawn(mixed(f, f)),
            spawn(inRecord({
                a: f,
                b: f
            })),
            spawn(inArray([
                f,
                f,
                f
            ])),
            spawn(mixed(f, f)),
            spawn(inRecord({
                a: f,
                b: f
            })),
            spawn(inArray([
                f,
                f,
                f
            ]))
        ];
        const made = [
            spawn(back(f)),
            spawn(back(f))
        ];
        for (const t of tasks){
            right += await t ? 1 : 0;
        }
        for (const m of made){
            const [a, b] = await m;
            right += a === b && a(2) === f(2) ? 1 : 0;
        }
    }
    return right;
}
const arrow = (x)=>x + 1;
const k = {
    by: 3
};
const holds = (x)=>x + k.by;
console.log(await run(arrow), await run(Maths.twice), await run(half), await run(holds));
async function inside() {
    const own = (x)=>x + 5;
    const other = (x)=>x + 5;
    console.log(await run(own), await run(other), own === other);
}
await inside();
