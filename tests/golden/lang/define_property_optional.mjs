// Node twin of define_property_optional.velt: prints define_property_optional.out.
const o = {
    a: 1
};
Object.defineProperty(o, "on", {
    value: ()=>"on"
});
console.log(o.on?.(), o.a);
const s = {
    v: 1,
    zz: 2
};
Object.defineProperty(s, "zz", {
    value: 7
});
console.log(s, Object.keys(s).join());
s.zz = 8;
console.log(s.zz);
