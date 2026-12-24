class P {
    n;
    constructor(n){
        this.n = n;
    }
}
function strings(i) {
    let v = "a long old string kept on the heap " + i;
    const set = ()=>{
        v = "another long string on the heap " + i;
        return "a";
    };
    return [
        v,
        set()
    ];
}
function arrays(i) {
    let v = [
        i,
        i
    ];
    const set = ()=>{
        v = [
            9,
            9,
            9
        ];
        return [
            3
        ];
    };
    return [
        v,
        set()
    ];
}
function classes(i) {
    let v = new P(i);
    const set = ()=>{
        v = new P(9);
        return "a";
    };
    return [
        v,
        set()
    ];
}
function anys(i) {
    let v = {
        k: "a long string in an object " + i
    };
    const set = ()=>{
        v = "new";
        return [
            "a"
        ];
    };
    return [
        v,
        ...set()
    ];
}
function unions(i) {
    let v = i > 0 ? new P(i) : "none";
    const set = ()=>{
        v = "x";
        return "a";
    };
    return [
        v,
        set()
    ];
}
function functions(i) {
    const text = "captured by the first function " + i;
    let v = ()=>text.length;
    const set = ()=>{
        v = ()=>0;
        return ()=>1;
    };
    const fs = [
        v,
        set()
    ];
    return fs[0]() + fs[1]();
}
function objects(i) {
    let v = {
        k: i
    };
    const set = ()=>{
        v = "new";
        return "a";
    };
    return {
        x: v,
        y: set()
    };
}
function tuples(i) {
    let v = [
        i,
        i
    ];
    const set = ()=>{
        v = null;
        return "a";
    };
    return [
        v,
        set()
    ];
}
function again(i) {
    let v = "a long string that may stay in place " + i;
    const set = ()=>{
        if (i % 2 === 0) {
            v = "a long string that takes its place " + i;
        }
        return "a";
    };
    const r = [
        v,
        set()
    ];
    return r.join() + "|" + v;
}
function converted(i) {
    let v = new P(i);
    let t = "a long string on the heap here " + i;
    let a = [
        i,
        i
    ];
    const set = ()=>{
        v = null;
        t = null;
        a = undefined;
        return "a";
    };
    const os = [
        {
            p: v,
            t
        },
        {
            p: null,
            t: set()
        }
    ];
    const ds = [
        [
            a,
            set()
        ]
    ];
    return [
        os,
        ds
    ];
}
function optional(i) {
    let v = new P(i);
    const set = ()=>{
        v = new P(9);
        return null;
    };
    return [
        v,
        set()
    ];
}
async function awaited(i) {
    let v = [
        i,
        i
    ];
    const set = async ()=>{
        v = null;
        return "a";
    };
    return [
        v,
        await set()
    ];
}
function* yielded(i) {
    let v = "a long string a generator holds " + i;
    const set = ()=>{
        v = "another long string a generator holds " + i;
        return "a";
    };
    yield [
        v,
        set()
    ];
}
async function main() {
    for(let i = 1; i < 4; i++){
        console.log(strings(i).join(), JSON.stringify(arrays(i)), JSON.stringify(classes(i)));
        console.log(JSON.stringify(anys(i)), JSON.stringify(unions(i)), functions(i));
        console.log(JSON.stringify(objects(i)), JSON.stringify(tuples(i)), again(i));
        console.log(JSON.stringify(converted(i)), JSON.stringify(optional(i)));
        console.log(JSON.stringify(await awaited(i)), JSON.stringify([
            ...yielded(i)
        ]));
    }
}
await main();
