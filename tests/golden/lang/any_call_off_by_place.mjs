class Listed extends Error {
    items = [
        1,
        2,
        3
    ];
    kind = "b";
}
function boom(n) {
    if (n < 0) {
        throw new RangeError("neg " + n);
    }
    return n;
}
const table = {
    boom
};
function unrelated(name) {
    try {
        table.boom(-1);
    } catch (e) {
        console.log(name, "caught", e.message);
    }
}
async function later(name) {
    try {
        await Promise.resolve();
        table.boom(-2);
    } catch (e) {
        console.log(name, "caught", e.message);
    }
}
function objectOr(x) {
    if (x > 10) {
        const f = {
            code: x
        };
        throw f;
    }
    return table.boom(x);
}
function object(x) {
    return objectOr(x);
}
function arrayOr(x) {
    if (x > 10) {
        throw [
            x,
            x + 1
        ];
    }
    return table.boom(x);
}
function array(x) {
    return arrayOr(x);
}
function listedOr(x) {
    if (x > 10) {
        throw new Listed("listed");
    }
    return table.boom(x);
}
function countedOr(x) {
    if (x > 10) {
        throw new Listed("counted");
    }
    return table.boom(x);
}
function callback() {
    try {
        countedOr(12);
    } catch (e) {
        console.log("callback", e.items.map((i)=>i + 1).join());
    }
}
function* counted(n) {
    for(let i = 0; i < n; i++){
        yield table.boom(i);
    }
}
function summed() {
    const all = counted(3);
    let sum = 0;
    for (const x of all){
        sum += x;
    }
    console.log("sum", sum);
}
async function main() {
    unrelated("first");
    console.log(object(1), array(1), listedOr(1));
    try {
        object(11);
    } catch (e) {
        console.log("object", e.code);
    }
    try {
        array(11);
    } catch (e) {
        console.log("array", e.length, e[1]);
    }
    try {
        listedOr(11);
    } catch (e) {
        console.log("listed", e.items.map((i)=>i * 2).join());
    }
    try {
        listedOr(12);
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
    callback();
    summed();
    unrelated("last");
    await later("later");
}
main();
