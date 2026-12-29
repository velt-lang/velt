// Classes named where any value is taken. One is only compared; each other one is also kept in one way,
class Compared {
    static made = 1;
}
class Key {
    static made = 2;
}
class Element {
    static made = 3;
}
class Field {
    static made = 4;
}
class Passed {
    static made = 5;
}
class Returned {
    static made = 6;
}
class Constant {
    static made = 7;
}
class Chosen {
    static made = 8;
}
class Value {
    static made = 9;
}
class Default {
    static made = 10;
}
class Held {
    static made = 11;
    static self = Held;
}
const o = new Compared();
const at = new Map();
console.log(o.constructor === Compared, at.constructor === Compared);
const keys = new Map([
    [
        Key,
        1
    ]
]);
for (const k of keys.keys()){
    console.log(k.made);
}
const list = [
    Element
];
console.log(list[0].made);
const row = {
    of: Field
};
console.log(row.of.made);
const show = (k)=>console.log(k.made);
show(Passed);
const give = ()=>Returned;
console.log(give().made);
const constant = Constant;
console.log(constant === Constant, constant.made);
const chosen = at.size === 0 ? Chosen : null;
console.log(chosen.made);
const table = {
    value: Value
};
for (const v of Object.values(table)){
    console.log(v.made);
}
function byDefault(k = Default) {
    return k.made;
}
console.log(byDefault());
console.log(Held.self.made);
