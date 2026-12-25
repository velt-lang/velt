// An `any` converted to a union's member, or to an object type inside an interface's field, keeps
// the keys that type lacks, as Node's object does (#5360).

const make = ()=>{
    const s = Object.create(null);
    s.d = 1;
    s.head = 2;
    return s;
};
const show = (a)=>`${a.head} ${Object.keys(a).join()}`;
const run = (f, x)=>f(x);
console.log(run((s)=>typeof s === "string" ? s : show(s), make()));
console.log(run((s)=>typeof s === "string" ? s : show(s), "text"));
console.log(run((s)=>show(s), make()));
console.log(run((s)=>show(s), make()));
const source = {
    one: make(),
    many: [
        make()
    ],
    maybe: make(),
    either: make(),
    extra: 3
};
const outer = source;
const alias = source;
console.log(show(outer.one), "|", show(outer.many[0]), "|", show(outer.maybe), "|", show(outer.either));
console.log(show(alias.one), "|", outer.extra, alias.extra);
