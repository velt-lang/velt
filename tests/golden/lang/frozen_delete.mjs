const message = (e)=>e.message;
const o = {
    a: 1,
    b: "x"
};
Object.freeze(o);
try {
    delete o.a;
    console.log("deleted");
} catch (e) {
    console.log(e instanceof TypeError, message(e));
}
console.log(o.a, JSON.stringify(o), delete o.in);
try {
    console.log(delete o["a"]);
} catch (e) {
    console.log(message(e));
}
function cut(x) {
    try {
        return delete x.a;
    } catch (e) {
        console.log(message(e));
        return false;
    }
}
const free = {
    a: 2,
    b: "y",
    in: {
        k: "k"
    }
};
console.log(cut(o), cut(free), JSON.stringify(o), JSON.stringify(free));
const list = [
    {
        a: 1,
        b: "p",
        in: {
            k: "k"
        }
    },
    {
        a: 2,
        b: "q"
    }
];
Object.freeze(list[0]);
console.log(list.map((x)=>cut(x)).join());
const first = list[0];
if (first.in) {
    delete first.in.k;
}
console.log(JSON.stringify(list), Object.isFrozen(list[1]));
try {
    o.a = undefined;
} catch (e) {
    console.log(message(e));
}
