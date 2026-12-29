// The class is in one module, which compares it; the module that reads its static members is another.
import { classOf, Far, isFar } from "./_class_kept_module.mjs";
const o = new Far();
console.log(isFar(o), isFar({
    a: 1
}));
const k = classOf(o);
console.log(k.made, k.twice([
    1,
    2
]));
