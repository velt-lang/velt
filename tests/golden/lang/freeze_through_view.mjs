const proxy = new Proxy({
    a: 1
}, {});
console.log(proxy.a);
const message = (e)=>e.message;
const one = {
    a: 1,
    b: "x"
};
const part = one;
console.log(Object.isFrozen(part), Object.isFrozen(one));
Object.freeze(part);
console.log(Object.isFrozen(part), Object.isFrozen(one));
try {
    one.a = 3;
} catch (e) {
    console.log(message(e));
}
try {
    one.b = "y";
} catch (e) {
    console.log(message(e));
}
try {
    part.a = 4;
} catch (e) {
    console.log(message(e));
}
console.log(one.a, one.b, part.a);
const two = {
    a: 1,
    b: "x"
};
const seen = two;
Object.freeze(two);
console.log(Object.isFrozen(seen));
try {
    seen.a = 5;
} catch (e) {
    console.log(message(e));
}
console.log(two.a);
function lock(p) {
    return Object.freeze(p);
}
const three = {
    a: 1,
    b: "x"
};
const locked = lock(three);
console.log(Object.isFrozen(locked), Object.isFrozen(three));
const own = {
    a: 6
};
lock(own);
try {
    own.a = 7;
} catch (e) {
    console.log(message(e));
}
console.log(own.a);
const target = {
    a: 1
};
const typed = new Proxy(new Proxy(target, {}), {});
Object.freeze(typed);
try {
    target.a = 8;
} catch (e) {
    console.log(message(e));
}
console.log(target.a, Object.isFrozen(target), Object.isFrozen(typed));
const free = {
    a: 1
};
free.a = 9;
const loose = {
    a: 1,
    b: "z"
};
loose.a = 10;
console.log(free.a, loose.a, Object.isFrozen(free), Object.isFrozen(loose));
const named = {
    name: "n",
    size: 1
};
Object.freeze(named);
console.log(Object.isFrozen(named));
try {
    named.size = 2;
} catch (e) {
    console.log(message(e));
}
console.log(named.size);
