// Node twin of fn_props_spawn_no_captures.velt: prints fn_props_spawn_no_captures.out.
const spawn = (task) => task;
const z = ()=>1;
z.self = z;
async function own(f) {
    return `${f.self === f} ${f.self.self()} ${Object.keys(f).join()}`;
}
console.log(await spawn(own(z)), z.self === z);
const a = ()=>1;
const b = ()=>2;
a.other = b;
b.other = a;
async function both(x) {
    return `${x()} ${x.other()} ${x.other.other === x}`;
}
console.log(await spawn(both(a)), await spawn(both(b)));
async function list(fs) {
    return `${fs[0] === fs[1]} ${fs[0].other === fs[2]} ${new Set(fs).size}`;
}
console.log(await spawn(list([
    a,
    a,
    b
])));
const holder = {
    f: z
};
z.holder = holder;
async function held(h) {
    return `${h.f.holder === h} ${h.f.self === h.f}`;
}
console.log(await spawn(held(holder)));
const back = await spawn((async (f)=>f)(a));
console.log(back(), back.other.other === back);
