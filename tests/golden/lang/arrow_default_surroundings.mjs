class Fmt {
    sep = ",";
    opts = {
        sep: "-"
    };
    join = (xs, sep = this.sep)=>xs.join(sep);
    from = ({ sep = this.sep, n = this.sep.length } = this.opts)=>`${sep}${n}`;
    nested = ()=>(pre = this.sep)=>(post = pre + this.sep)=>pre + post;
    make = (cb = ()=>this.sep)=>cb();
    static of(sep) {
        const f = new Fmt();
        f.sep = sep;
        return f;
    }
}
const f = Fmt.of(";");
console.log(f.join([
    1,
    2
]), f.join([
    1,
    2
], "|"), f.from(), f.from({}), f.from({
    sep: "x",
    n: 3
}), f.nested()()(), f.nested()("a")("b"), f.make(), f.make(()=>"own"));
f.sep = "/";
console.log(f.join([
    1,
    2
]), f.join([
    3,
    4
], undefined), f.make());
function counter(start, names) {
    let calls = 0;
    const next = (by = start, list = names)=>{
        calls++;
        list.push("n" + by);
        return calls + by;
    };
    const later = async (ms = start * 2)=>ms;
    return {
        next,
        later,
        count: ()=>calls
    };
}
const names = [];
const c = counter(10, names);
console.log(c.next(), c.next(1), c.next(undefined, []), c.count(), names);
c.later().then((v)=>console.log(v));
function pick(flag) {
    const other = flag ? "yes" : "no";
    const g = (v = other)=>v.toUpperCase();
    const cb = g;
    const strict = (v = other)=>v + "!";
    return [
        g(),
        cb(),
        cb("z"),
        strict("s"),
        [
            "a"
        ].map((x, i, all = [
            other
        ])=>x + i + all.length).join()
    ];
}
console.log(pick(true), pick(false));
for (const i of [
    1,
    2
]){
    const h = (k = i * 2)=>k;
    console.log(h(), h(9));
}
class E1 {
    limit = 3;
    big(xs) {
        const over = (n, max = this.limit)=>n > max;
        return xs.filter((x)=>over(x));
    }
}
console.log(new E1().big([
    1,
    4,
    5
]));
class A {
    k = 5;
    f = (x = this.k)=>x;
    g = (x, y = x + this.k)=>x + y;
    h = ({ a = this.k } = {})=>a;
    m(q = this.k) {
        return ((r = this.k)=>r + q)();
    }
}
const aa = new A();
console.log(aa.f(), aa.f(2), aa.g(1), aa.h(), aa.h({
    a: 1
}), aa.m());
aa.k = 9;
console.log(aa.f(), aa.g(1), aa.h());
