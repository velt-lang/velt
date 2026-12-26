// Node twin of literal_accessors_conditional.velt.
const second = (k)=>k ? {
        a: 1,
        b: -1
    } : {
        a: 1,
        get b () {
            return this.a * 100;
        }
    };
const first = (k)=>k ? {
        a: 1,
        get b () {
            return this.a * 100;
        }
    } : {
        a: 1,
        b: -1
    };
const both = (k)=>k ? {
        a: 1,
        get b () {
            return this.a * 100;
        }
    } : {
        a: 5,
        get b () {
            return this.a * 10;
        }
    };
for (const make of [
    second,
    first,
    both
]){
    for (const k of [
        true,
        false
    ]){
        const c = make(k);
        c.a = 2;
        console.log(c.b);
        c.a = 3;
        console.log(c.b);
    }
}
function changed(c) {
    c.a = 6;
    return c.b;
}
const yes = second(true).b < 0;
const xs = [];
xs.push(yes ? {
    a: 1,
    get b () {
        return this.a * 7;
    }
} : {
    a: 1,
    b: 2
});
xs[0].a = 2;
console.log(xs[0].b);
const maybe = yes ? {
    a: 1,
    get b () {
        return this.a + 1;
    }
} : null;
if (maybe !== null) {
    maybe.a = 9;
}
console.log(maybe?.b);
const nested = yes ? yes ? {
    get a () {
        return xs.length;
    }
} : {
    a: 1
} : {
    a: 2,
    b: 3
};
xs.pop();
console.log(nested.a, nested.b);
console.log(changed(yes ? {
    a: 1,
    get b () {
        return this.a;
    }
} : {
    a: 0,
    b: 0
}));
const other = null ?? {
    a: 1,
    get b () {
        return this.a * 3;
    }
};
other.a = 4;
console.log(other.b);
