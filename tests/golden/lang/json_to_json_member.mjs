const b = {
    v: 1,
    toJSON () {
        return "B";
    }
};
console.log(JSON.stringify(b));
console.log(JSON.stringify({
    b
}));
console.log(JSON.stringify(b, (k, v)=>v));
const c = {
    v: 1,
    toJSON: (k)=>"C" + k
};
console.log(JSON.stringify([
    c
], null, 2));
const t = {
    v: 1,
    toJSON: ()=>"T"
};
console.log(JSON.stringify(t));
const i = {
    v: 1,
    toJSON () {
        return "I";
    }
};
console.log(JSON.stringify(i));
console.log(JSON.stringify({
    i
}));
class P {
    v = 1;
    toJSON = ()=>"P";
}
console.log(JSON.stringify(new P()));
const src = {
    v: 1,
    go () {},
    toJSON () {
        return "S";
    }
};
const h = src;
console.log(JSON.stringify(h));
console.log(JSON.stringify([
    h
]));
console.log(JSON.stringify({
    h
}, (k, v)=>v));
class D {
    v = 1;
    go() {}
    toJSON = ()=>"D";
}
const d = new D();
console.log(JSON.stringify(d));
class A {
    v = 1;
    f = ()=>1;
}
class E extends A {
    toJSON = ()=>"E";
}
const l = [
    new A(),
    new E()
];
console.log(JSON.stringify(l));
