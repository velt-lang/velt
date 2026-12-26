// A method read as a value where a function or nothing is expected takes the parameters of the
// expected type, also those whose defaults the method applies itself.
class I {
    q(a, b = a) {
        return a + ":" + b;
    }
    r(a, b = a) {
        return a + ":" + b;
    }
    c(a, b = () => a) {
        return a + ":" + b();
    }
}
const i = new I();
class J {
    r(a, b = a * 2) {
        return a + "/" + b;
    }
    q(a, b = a) {
        return a + "/" + b;
    }
}
const p = new J();
console.log(p.q(1, null), p.q(1), p.q(1, 4), p.r(1), p.r(1, 5), p.q?.(3, 9));
const g1 = i.q;
console.log(g1(1, null), g1(1), g1(1, 4));
const g2 = i.r;
console.log(g2(1), g2(1, 4));
const g3 = i.c;
console.log(g3(1, () => 7), g3(1));
const g4 = i.r;
console.log(g4(1), g4(1, 4));
function call(f) {
    return f ? f(1, 4) + f(1, null) : "-";
}
console.log(call(i.q), call());
const o = { f: i.q };
console.log(o.f(1, 4), o.f?.(2, null));
const t = [i.r];
console.log(t[0](1, 4));
