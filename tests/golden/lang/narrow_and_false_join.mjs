// The false branch of `&&` narrows to what both of its cases establish (#4000): the left side
// false, or it true and the right side false, the complement of `||`'s true branch. After
// `if (!(x instanceof A) && !(x instanceof B)) return;`, `x` is `A | B`.
class A {
    a = 1;
    name() {
        return "a";
    }
}
class B {
    b = 2;
    name() {
        return "b";
    }
}
class C {
    c = 3;
}
function early(x) {
    if (!(x instanceof A) && !(x instanceof B))
        return "c" + x.c;
    if (x instanceof A)
        return x.name() + x.a;
    return x.name() + x.b;
}
function ternary(x) {
    return !(x instanceof A) && !(x instanceof B) ? "c" : x.name();
}
function elseBranch(x) {
    if (!(x instanceof B) && !(x instanceof C)) {
        return "a" + x.a;
    }
    else {
        return x instanceof B ? "b" + x.b : "c" + x.c;
    }
}
function typeofs(v) {
    if (typeof v !== "string" && typeof v !== "number")
        return "bool " + (v ? "yes" : "no");
    return "text " + v.toString().length;
}
function nullable(x) {
    if (x === null || (!(x instanceof A) && !(x instanceof B)))
        return "none";
    return x.name();
}
function main() {
    const xs = [new A(), new B(), new C()];
    for (const x of xs) {
        console.log(early(x), ternary(x), elseBranch(x));
    }
    console.log(typeofs("abc"), typeofs(12345), typeofs(true));
    console.log(nullable(new A()), nullable(new B()), nullable(null));
}
main();
