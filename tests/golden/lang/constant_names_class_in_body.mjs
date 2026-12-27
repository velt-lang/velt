// Node twin of constant_names_class_in_body.velt: prints its .out.

function kind(v) {
  try {
    return v.constructor;
  } catch (e) {
    return null;
  }
}
function first() {
  return LIST.length;
}
const early = { size: () => LIST.length };

class Refused extends Error {
  code = 7;
}
class Folder {
  static onlyHere(k) {
    return LIST.length * 10 + k;
  }
  static refuse(what) {
    if (LIST.length > 0) {
      throw new Refused(`no ${what}`);
    }
    return 1;
  }
}
const LIST = [kind(1), kind("a"), kind(true)];

console.log(first(), early.size());
const k = kind(new Folder());
console.log(k.onlyHere(4), k === Folder);
try {
  k.refuse("way");
} catch (e) {
  console.log(e.message, e.code, e instanceof Refused);
}
