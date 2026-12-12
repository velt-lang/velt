// The Node twin of tests/golden/lang/record_rest_moved_copy.velt; its .out is what Node 22 prints.
"use strict";

function serializeAttrs(obj) {
  obj["seen"] = true;
  return Object.entries(obj)
    .filter(([, v]) => v !== undefined && v !== false)
    .map(([k, v]) => (v === true ? k : `${k}="${String(v)}"`))
    .join(" ");
}

function render(styles) {
  const out = [];
  for (const style of styles) {
    const { innerHTML, ...rest } = style;
    out.push(`<style ${serializeAttrs(rest)}>${innerHTML}</style>`);
  }
  return out;
}

// A record of the source's type written elsewhere, and records compared by identity.
const bag = { a: "1" };
bag["b"] = "2";
const same = (x, y) => x === y;

const styles = [{ media: "print", innerHTML: "a{}" }, { title: "t", innerHTML: "" }];
console.log(render(styles).join("\n"));
console.log(Object.keys(styles[0]).join(","), same(bag, bag), Object.keys(bag).join(","));
