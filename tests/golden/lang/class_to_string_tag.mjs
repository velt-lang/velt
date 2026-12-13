// Node twin of class_to_string_tag.velt.
class Tag {
  y = 1;
  get [Symbol.toStringTag]() {
    return "Tag";
  }
}
class Sub extends Tag {}
class Field {
  [Symbol.toStringTag] = "Fld";
}

function main() {
  const t = new Tag();
  console.log(t[Symbol.toStringTag], Object.prototype.toString.call(t), `${t}`, String(t));
  const s = new Sub();
  console.log(Object.prototype.toString.call(s), `${s}`);
  const f = new Field();
  console.log(Object.prototype.toString.call(f), `${f}`);
  const a = t;
  console.log(`${a}`);
}

main();
