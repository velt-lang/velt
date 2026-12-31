// By hand: what the compiler would write for ours.tsx, solid.tsx and sigx.tsx alike. The three
// differ only in how a cell is written in the source; here each cell is a field.
import { attr, choose, clone, mark, on, patchPieces, piece, template, text } from "./live.js";

const panelT = template('<section><h2> </h2><button class="toggle"> </button><!></section>');
class Panel {
  changed = 0; ended = false; depth = 1; pieces = new Set();
  open = true;                                        // the cell; bit 1
  constructor(title, children) {                      // props: bits 2 and 4
    this.title = title;
    this.children = children;
    this.el = clone(panelT);
    const h2 = this.el.firstChild, button = h2.nextSibling;
    this.t0 = h2.firstChild;
    this.t1 = button.firstChild;
    on(button, "click", () => { this.open = !this.open; mark(this, 1); });
    this.place = { shown: null, end: button.nextSibling };
    this.patch(-1);
  }
  patch(c) {
    if (c & 2) text(this.t0, this.title);
    if (c & 1) text(this.t1, this.open ? "Close" : "Open");
    if (c & 5) choose(this.place, this.open ? this.children : null);
  }
}

const cartT = template('<p><b> </b><button class="add">Add</button></p>');
class Cart {
  changed = 0; ended = false; depth = 0; pieces = new Set();
  count = 0;                                          // the cell; bit 1
  constructor() {
    // The JSX between <Panel> and </Panel> belongs to Cart, which wrote it.
    const children = piece(this, (p) => {
      const el = clone(cartT), b = el.firstChild;
      p.el = el;
      p.t0 = b.firstChild;
      on(b.nextSibling, "click", () => { this.count += 1; mark(this, 1); });
      return el;
    }, (p, c) => {
      if (c & 1) attr(p.el, "class", this.count > 1 ? "many" : "few"), text(p.t0, this.count);
    });
    this.panel = new Panel(`Cart, ${this.count}`, children);
    this.el = this.panel.el;
  }
  patch(c) {
    if (c & 1) this.panel.title = `Cart, ${this.count}`, mark(this.panel, 2);
    patchPieces(this, c);
  }
}
globalThis.start = (root) => root.append(new Cart().el);
export { setTiming } from "./live.js";
