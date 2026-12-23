const bare = Object.create(null);
const rec = {
    a: 1
};
const x = bare;
console.log(x instanceof Object, bare instanceof Object, rec instanceof Object);
const y = rec;
console.log(y instanceof Object, [] instanceof Object, 3 instanceof Object);
const z = null;
const g = ()=>1;
console.log(z instanceof Object, g instanceof Object, new Map() instanceof Object);
