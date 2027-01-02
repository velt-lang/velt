// Node twin of constant_names_class_typed.velt: prints its .out.


function component(v) {
  return v.constructor === String ? "text" : "other";
}
function editable(v) {
  return component(v);
}

const themes = {
  name: "themes",
  setup: (v) => {
    try {
      return editable(v);
    } catch (e) {
      return "bad";
    }
  },
};
const PLAIN = [themes, { name: "own", setup: (v) => editable(v) }];

class Folder {
  n;
  constructor() {
    this.n = PLAIN.length + themes.name.length;
  }
}
class Shop {
           app = new Folder();
  static async trusted() {
    return new Shop();
  }
}

console.log(PLAIN.map((p) => p.name).join(), new Folder().n, new Shop().app.n);
console.log(PLAIN[0].setup(new Folder()), PLAIN[0].setup("a"), PLAIN[1].setup("b"));
const shop = Shop;
const made = await (shop.trusted());
console.log(made.app.n);
