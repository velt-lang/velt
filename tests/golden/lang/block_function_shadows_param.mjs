const one = () => 1;
// Parameters of an arrow whose body is an expression.
const plain = (mk) => [1].map(() => {
    function mk() {
        return 2;
    }
    return mk();
});
const byDefault = (mk = one) => [1].map(() => {
    function mk() {
        return 3;
    }
    return mk();
});
const byPattern = ({ mk }, [other]) => [1].map(() => {
    function mk() {
        return 4;
    }
    function other() {
        return 40;
    }
    return mk() + other();
});
const byRest = (...mk) => [1].map(() => {
    function mk() {
        return 5;
    }
    return mk();
});
const nested = (mk) => (n) => [n].map((k) => {
    function mk() {
        return k * 6;
    }
    return mk();
});
const later = async (mk) => await Promise.all([1].map(async () => {
    function mk() {
        return 7;
    }
    return mk();
}));
const generic = (mk, xs) => xs.map(() => {
    function mk() {
        return 8;
    }
    return mk();
});
console.log(plain(one), byDefault(), byPattern({ mk: one }, [one]), byRest(1, 2));
console.log(nested(one)(2), await later(one), generic("s", ["a", "b"]));
// The parameter itself, where no function has its name.
const both = (mk) => [mk(), ...[1].map(() => {
        function mk() {
            return 9;
        }
        return mk();
    }), mk()];
console.log(both(one));
// A default value sees the parameters before it.
function inDefault(mk, f = () => {
    function mk() {
        return 10;
    }
    return mk();
}) {
    return mk + "," + f();
}
const arrowDefault = (mk, f = () => {
    function mk() {
        return 11;
    }
    return mk();
}) => mk + "," + f();
console.log(inDefault(1), arrowDefault(1));
// The head of a loop, and a variable of another case.
for (let mk = 0; [1].some(() => {
    function mk() {
        return 12;
    }
    return mk() === 12;
}) && mk < 2; mk++) {
    console.log("loop", mk);
}
function cases(n) {
    switch (n) {
        case 0:
            const mk = 13;
            return mk;
        default: {
            function mk() {
                return 14;
            }
            return mk();
        }
    }
}
console.log(cases(0), cases(1));
// A function in one function, a variable of its name in another.
function apart() {
    function mk() {
        return 15;
    }
    return mk();
}
function variable() {
    const mk = 16;
    return mk;
}
console.log(apart(), variable());
