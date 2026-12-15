// Node twin of in_key_symbol_member.velt.
const TAG = Symbol("tag");
class Person {
  name = "Ada";
  age = 36;
  greet() {
    return "hi " + this.name;
  }
}
function has(n, k) {
  return k in n;
}
const p = new Person();
console.log(has(p, "name"), has(p, "age"), has(p, "greet"), has(p, "nope"), has(p, "tag"));
const tagged = { name: "Bo", greet: () => "hey" };
console.log(TAG in tagged, "name" in tagged);
