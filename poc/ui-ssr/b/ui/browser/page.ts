// The renderer of a page.

import { bindModel, setAttr } from "../../../ui/browser/place";
import type { Renderer, Shape } from "./core/renderer";

const SVG = "http://www.w3.org/2000/svg";

function built({ tag, fixed, children }: Shape, svg: boolean): Node {
  svg = tag === "svg" || svg;
  const el = tag === "" ? document.createDocumentFragment() : svg ? document.createElementNS(SVG, tag) : document.createElement(tag);
  for (const name in fixed) (el as Element).setAttribute(name, fixed[name]);
  for (const c of children) el.appendChild(typeof c === "string" ? new Text(c) : built(c, svg && tag !== "foreignObject"));
  return el;
}

export const page: Renderer<Node> = {
  make(shape, parent) {
    if (typeof shape === "string") return new Text(shape);
    const kept = (shape.kept ??= [null, null]) as (Node | null)[];
    const svg = (parent as Element).namespaceURI === SVG && (parent as Element).localName !== "foreignObject";
    return (kept[svg ? 1 : 0] ??= built(shape, svg)).cloneNode(true);
  },
  first: (node) => node.firstChild,
  next: (node) => node.nextSibling,
  parent: (node) => node.parentNode!,
  text(node, s) {
    (node as Text).data = s;
  },
  attr: (node, name, value) => setAttr(node as HTMLElement, name, value),
  listen: (node, name, to) => node.addEventListener(name.slice(2).toLowerCase(), to),
  model: (node, model, found) => bindModel(node as HTMLInputElement, model, found),
  put(parent, node, before) {
    // A node that only moves keeps its focus, its scrolling and its frames, where the browser can.
    if (node.parentNode === parent && "moveBefore" in parent) (parent as any).moveBefore(node, before);
    else parent.insertBefore(node, before);
  },
  remove(parent, node) {
    parent.removeChild(node);
  },
  empty(parent) {
    parent.textContent = "";
  },
  found: {
    tag: (node) => (node instanceof Element ? node.localName : ""),
    text: (node) => (node instanceof Text ? node.data : null),
    mark: (node) => (node instanceof Comment ? node.data : null),
    split(node, length) {
      (node as Text).splitText(length);
    },
    differs: (found, wanted) => console.warn("hydration: the page has", found, "where the app makes", wanted),
  },
};
