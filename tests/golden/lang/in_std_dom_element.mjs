// Node twin of in_std_dom_element.velt: the same class without types.
class FakeInput {
  tagName = "INPUT";
  id = "";
  className = "";
  innerHTML = "";
  outerHTML = "";
  namespaceURI = null;
  nodeType = 1;
  nodeName = "INPUT";
  nodeValue = null;
  textContent = null;
  isConnected = false;
  parentNode = null;
  parentElement = null;
  firstChild = null;
  lastChild = null;
  nextSibling = null;
  previousSibling = null;
  childNodes = [];
  children = [];
  firstElementChild = null;
  lastElementChild = null;
  value = "";
  attrs = [];
  addEventListener(_type, _cb, _o) {}
  removeEventListener(_type, _cb, _o) {}
  dispatchEvent(_e) {
    return false;
  }
  appendChild(node) {
    return node;
  }
  insertBefore(node, _child) {
    return node;
  }
  removeChild(child) {
    return child;
  }
  replaceChild(_node, child) {
    return child;
  }
  cloneNode(_subtree) {
    return this;
  }
  contains(_other) {
    return false;
  }
  compareDocumentPosition(_other) {
    return 0;
  }
  querySelector(_s) {
    return null;
  }
  querySelectorAll(_s) {
    return [];
  }
  remove() {}
  getAttribute(_n) {
    return null;
  }
  setAttribute(n, v) {
    this.attrs.push(n + "=" + v);
  }
  setAttributeNS(_ns, n, v) {
    this.attrs.push(n + "=" + v);
  }
  removeAttribute(_n) {}
  removeAttributeNS(_ns, _n) {}
  hasAttribute(_n) {
    return false;
  }
  matches(_s) {
    return false;
  }
  scrollIntoView(_arg) {}
}

function setProp(dom, key, v) {
  if (key in dom) {
    return "property " + key;
  }
  dom.setAttribute(key, v);
  return "attribute " + key;
}

function literalKeys(dom) {
  return ["tagName" in dom, "value" in dom, "maxLength" in dom, "toString" in dom].join(" ");
}

function first(xs) {
  return xs[0];
}

const el = new FakeInput();
console.log(setProp(el, "value", "x"));
console.log(setProp(el, "tagName", "x"));
console.log(setProp(el, "getAttribute", "x"));
console.log(setProp(el, "toString", "x"));
console.log(setProp(el, "aria-label", "y"));
console.log(el.attrs.join(","));
console.log(literalKeys(el));
const held = first([el]);
console.log("value" in held, "nope" in held);
const loose = el;
const back = loose;
const keys = ["value", "attrs", "nodeType", "missing"];
console.log(keys.map((k) => k in back).join(" "));
