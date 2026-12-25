function boom(n) {
    if (n > 1) throw new Error("boom " + n);
    return n;
}
const table = {
    boom,
    id: (n)=>n
};
function helper(n) {
    return table.boom(n);
}
function here(name) {
    try {
        table.boom(2);
        console.log("not reached");
    } catch (e) {
        console.log(name, "in the function:", e.message);
    }
    try {
        helper(3);
        console.log("not reached");
    } catch (e) {
        console.log(name, "in a function called:", e.message);
    }
}
class MyErr extends Error {
    items = [
        1,
        2,
        3
    ];
    kind = "b";
}
function both(x) {
    if (x > 10) throw new MyErr("my");
    return helper(x);
}
try {
    console.log(both(1));
    both(11);
} catch (e) {
    console.log(e.items.map((i)=>i * 2).join());
}
try {
    both(11);
} catch (e) {
    switch(e.kind){
        case "a":
            console.log("A");
            break;
        case "b":
            console.log("B");
            break;
    }
}
function str(x) {
    if (x > 10) throw "big " + x;
    return helper(x);
}
try {
    str(11);
} catch (e) {
    console.log(e.length, e);
}
const typed = both;
try {
    console.log(typed(1));
    typed(12);
} catch (e) {
    console.log(e.message, e.items.length);
}
class Numbers {
    *[Symbol.iterator]() {
        yield helper(1);
        yield helper(0);
    }
}
console.log([
    ...new Numbers()
].join());
function* from(x) {
    yield helper(x);
    yield* [
        helper(x - 1)
    ];
}
const it = from(1);
console.log(it.next().value);
async function main() {
    const v = await new Promise((res, rej)=>{
        const f = (x)=>helper(x) + 1;
        try {
            res(f(1));
        } catch (e) {
            rej(e);
        }
    });
    console.log(v);
    here("at the end");
}
here("at the start");
main();
