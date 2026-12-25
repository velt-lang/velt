class C {
    v = 3;
    m(k) {
        return this.v + k;
    }
}
function make(n) {
    return {
        get v () {
            return n;
        },
        next () {
            const c = C;
            return new c().m(n) + other();
        }
    };
}
function other() {
    const c = C;
    const f = withDefault;
    return new c().m(1) + f();
}
function withDefault(g = ()=>5) {
    return g();
}
function make2(n) {
    return {
        get v () {
            return n;
        },
        next () {
            const f = withDefault;
            return f() + other() + n;
        }
    };
}
function* count(n = 2) {
    for(let i = 0; i < n; i++){
        yield i;
    }
}
function all() {
    const g = count;
    return [
        ...g()
    ].length;
}
function make3(n) {
    return {
        get v () {
            return n;
        },
        next () {
            const g = count;
            return [
                ...g(3)
            ].length + all();
        }
    };
}
console.log(make(4).next(), make2(4).next(), make3(4).next(), other(), all());
class D {
    x;
    constructor(x){
        this.x = x;
    }
    g() {
        return this.x;
    }
}
function next(n) {
    return n + 1;
}
function whole(q) {
    return Number(q);
}
function twice() {
    let i = 0;
    const r = (()=>{
        const c = D;
        return new c(4).g();
    })();
    const w = next(3);
    i = 2;
    return [
        r,
        whole(i),
        w
    ];
}
console.log(String(twice()));
function shown(f) {
    return String(f());
}
function rest(...xs) {
    return xs;
}
function* some(n = 2) {
    for(let i = 0; i < n; i++){
        yield i;
    }
}
function* more(n = 2) {
    for(let i = 0; i < n; i++){
        yield i;
    }
}
console.log(shown(()=>{
    const g = some;
    return [
        ...g(3)
    ].length;
}), rest((()=>{
    const g = more;
    return [
        ...g(4)
    ].length;
})(), "a"));
