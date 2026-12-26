// Node twin of any_define_property_frozen.velt: prints any_define_property_frozen.out.
const ro = Object.freeze({
    a: 1,
    b: undefined,
    n: {
        k: 1
    }
});
try {
    console.log(Object.defineProperty(ro, "a", {
        value: 3
    }));
    console.log("define", "went on");
} catch (e) {
    console.log("define", e instanceof TypeError, e.message);
}
try {
    console.log(Object.defineProperty(ro, "a", {
        value: 1
    }) === ro);
    console.log("define same", "went on");
} catch (e) {
    console.log("define same", e instanceof TypeError, e.message);
}
try {
    console.log(Object.defineProperty(ro, "a", {
        value: 1,
        writable: true
    }));
    console.log("define writable", "went on");
} catch (e) {
    console.log("define writable", e instanceof TypeError, e.message);
}
try {
    console.log(Object.defineProperty(ro, "c", {
        value: 3
    }));
    console.log("define new", "went on");
} catch (e) {
    console.log("define new", e instanceof TypeError, e.message);
}
try {
    console.log(Object.defineProperties(ro, {
        a: {
            value: 1
        },
        b: {
            value: 3
        }
    }));
    console.log("define two", "went on");
} catch (e) {
    console.log("define two", e instanceof TypeError, e.message);
}
const plain = {
    a: 1
};
Object.defineProperty(plain, "a", {
    value: 2
});
Object.defineProperty(plain, "z", {
    value: 3
});
console.log(ro.a, plain.a, plain.z);
const typed = {
    a: 1
};
const seen = typed;
Object.freeze(typed);
try {
    Object.defineProperty(seen, "a", {
        value: 3
    });
    console.log("no throw");
} catch (e) {
    console.log(e.message);
}
try {
    typed.a = 4;
    console.log("no throw");
} catch (e) {
    console.log(e.message);
}
console.log(typed.a);
