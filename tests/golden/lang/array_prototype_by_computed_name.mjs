// Node twin of array_prototype_by_computed_name.velt: prints its .out.

const proto = Array.prototype;
const logged = [];
function wrap(name) {
    const original = proto[name];
    return (self, ...args)=>{
        logged.push(name);
        if (typeof original === "function") {
            return original.apply(self, args);
        }
        throw new TypeError(name + " is no method");
    };
}
const xs = [
    3,
    1,
    2
];
for (const name of [
    "push",
    "indexOf",
    "reverse",
    "sort",
    "pop",
    "nothing"
]){
    try {
        console.log(name, wrap(name)(xs, 1), xs);
    } catch (e) {
        console.log(e instanceof TypeError, e.message);
    }
}
console.log(logged, proto["nothing"]);
