{
    const t1 = 5;
    {
        function t(x) {
            return x + 1;
        }
        console.log(t(1));
    }
    console.log(t1);
}{
    const t = 5;
    {
        async function t1(x) {
            return x + 1;
        }
        console.log(await t1(1));
    }
    console.log(t);
}{
    function f() {
        const t = 5;
        {
            function t1(x) {
                return x + 1;
            }
            return t1(1) + 0;
        }
    }
    console.log(f());
}{
    const t = 5;
    {
        console.log(t2(1));
        function t2(x) {
            return x + 1;
        }
    }
    console.log(t);
}const add = 1;
const nums = [
    1,
    2,
    3
];
function outer(n) {
    let out = "";
    for (const add1 of nums){
        if (add1 > 1) {
            function add(a, b = 10) {
                return a + b + n;
            }
            out += add(1) + "," + add(1, 2) + ";";
            const g = add;
            out += g.name + ";";
        }
        out += add1 + "|";
    }
    {
        function fact(k) {
            return k < 2 ? 1 : k * fact(k - 1);
        }
        out += fact(5);
    }
    const fact1 = "F";
    return out + fact1;
}
console.log(outer(100), add);
const even = "e";
const odd = "o";
const log = [];
{
    function even1(n) {
        return n === 0 ? true : odd1(n - 1);
    }
    function odd1(n) {
        return n === 0 ? false : even1(n - 1);
    }
    console.log(even1(4), odd1(4));
}console.log(even, odd);
class K {
    v = 2;
    run(x) {
        const v = this.v;
        if (x) {
            function v1(q) {
                return q * 3;
            }
            return v1(x);
        }
        return v;
    }
}
console.log(new K().run(0), new K().run(5));
try {
    function log1(s) {
        console.log("fn", s);
    }
    log1("a");
} finally{
    log.push("z");
}
console.log(log);
switch(list().length){
    case 2:
        {
            function list() {
                return "inner";
            }
            console.log(list());
            break;
        }
}
function list() {
    return [
        1,
        2
    ];
}
{
    function* odd2() {
        yield 1;
        yield 3;
    }
    console.log([
        ...odd2()
    ]);
}const t3 = (a)=>a - 1;
{
    function t4(a) {
        return a + 1;
    }
    console.log(t4(1));
    {
        const t = 9;
        console.log(t);
    }
    console.log([
        1,
        2
    ].map(t4));
}console.log(t3(1));
function p(q) {
    {
        function q1() {
            return 4;
        }
        return q1() + 1;
    }
}
console.log(p(1));
