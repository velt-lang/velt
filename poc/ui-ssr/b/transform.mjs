// JSX of a render function as blocks: each JSX place is one template, made once, and an array of
// the values of its holes, in source order. A small stand-in for a compiler, on TypeScript's
// parser; esbuild calls it for .tsx. The library's side is ui/browser/core/block.ts.
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
const ts = createRequire(new URL("../bench/node/", import.meta.url))("typescript");

/** What a hole is: the library needs no look at the value to know how to write it. */
export const ANY = 0, TEXT = 1, ATTR = 2, HANDLER = 3, MODEL = 4;

export const blocks = {
  name: "blocks",
  setup(build) {
    build.onLoad({ filter: /\.tsx$/ }, (args) => ({ contents: transform(args.path, readFileSync(args.path, "utf8")), loader: "ts" }));
  },
};

export function transform(path, text) {
  const file = ts.createSourceFile(path, text, ts.ScriptTarget.ES2022, true, ts.ScriptKind.TSX);
  const templates = [];
  const isJsx = (n) => ts.isJsxElement(n) || ts.isJsxSelfClosingElement(n) || ts.isJsxFragment(n);

  /** The source of `node` with the JSX in it replaced. */
  function source(node) {
    if (isJsx(node)) return jsx(node);
    if (ts.isParenthesizedExpression(node) && isJsx(node.expression)) return jsx(node.expression);
    let out = "", at = node.getStart(file);
    ts.forEachChild(node, (c) => {
      const from = c.getStart(file);
      if (from < at) return;
      out += text.slice(at, from) + source(c);
      at = c.end;
    });
    return out + text.slice(at, node.end);
  }

  const parts = (n) => (ts.isJsxElement(n) ? n.openingElement : n);
  const isHost = (n) => !ts.isJsxFragment(n) && /^[a-z]/.test(parts(n).tagName.getText(file));

  function jsx(n) {
    if (!ts.isJsxFragment(n) && !isHost(n)) return component(n);
    const holes = [], kinds = [];
    const spec = ts.isJsxFragment(n) ? ["", {}, [], children(n, holes, kinds)] : host(n, holes, kinds);
    const name = `_t${templates.length}`;
    templates.push(`const ${name} = _tpl(${JSON.stringify(spec)}, ${JSON.stringify(kinds)});`);
    const key = keyOf(n);
    return holes.length === 0 && !key ? `${name}.still` : `_b(${name}, [${holes.join(", ")}]${key ? `, ${key}` : ""})`;
  }

  const attributes = (n) => (ts.isJsxFragment(n) ? [] : parts(n).attributes.properties);
  function keyOf(n) {
    const key = attributes(n).find((a) => a.name?.getText(file) === "key");
    return key && value(key);
  }
  const value = (a) => (a.initializer === undefined ? "true" : ts.isJsxExpression(a.initializer) ? source(a.initializer.expression) : JSON.stringify(decode(a.initializer.text)));

  function host(n, holes, kinds) {
    const fixed = {}, live = [];
    for (const a of attributes(n)) {
      if (ts.isJsxSpreadAttribute(a)) throw new Error(`${path}: a spread on an element is not in this study`);
      const name = a.name.getText(file);
      if (name === "key") continue;
      if (a.initializer === undefined) fixed[name] = "";
      else if (ts.isStringLiteral(a.initializer)) fixed[name] = decode(a.initializer.text);
      else {
        live.push([name, holes.length]);
        kinds.push(name === "model" ? MODEL : /^on[A-Z]/.test(name) ? HANDLER : ATTR);
        holes.push(value(a));
      }
    }
    return [parts(n).tagName.getText(file), fixed, live, ts.isJsxSelfClosingElement(n) ? [] : children(n, holes, kinds)];
  }

  /** Children of a template: texts, holes by number, elements. */
  function children(n, holes, kinds) {
    const out = [];
    for (const c of n.children) {
      if (ts.isJsxText(c)) {
        const s = clean(c.text);
        if (s !== "") out.push(s);
      } else if (ts.isJsxExpression(c)) {
        if (!c.expression) continue;
        if (ts.isStringLiteral(c.expression)) { out.push(c.expression.text); continue; }
        out.push(holes.length);
        kinds.push(ts.isTemplateExpression(c.expression) ? TEXT : ANY);
        holes.push(source(c.expression));
      } else if (isHost(c) && !keyOf(c)) out.push(host(c, holes, kinds));
      else if (ts.isJsxFragment(c)) out.push(...children(c, holes, kinds));
      else {
        out.push(holes.length);
        kinds.push(ANY);
        holes.push(jsx(c));
      }
    }
    return out;
  }

  function component(n) {
    const props = [];
    for (const a of attributes(n)) {
      if (ts.isJsxSpreadAttribute(a)) props.push(`...${source(a.expression)}`);
      else if (a.name.getText(file) !== "key") props.push(`${JSON.stringify(a.name.getText(file))}: ${value(a)}`);
    }
    if (ts.isJsxElement(n)) {
      const kids = [];
      for (const c of n.children) {
        if (ts.isJsxText(c)) { const s = clean(c.text); if (s !== "") kids.push(JSON.stringify(s)); }
        else if (ts.isJsxExpression(c)) { if (c.expression) kids.push(source(c.expression)); }
        else kids.push(jsx(c));
      }
      if (kids.length > 0) props.push(`children: ${kids.length === 1 ? kids[0] : `[${kids.join(", ")}]`}`);
    }
    const key = keyOf(n);
    return `_c(${parts(n).tagName.getText(file)}, { ${props.join(", ")} }${key ? `, ${key}` : ""})`;
  }

  const body = source(file);
  return `import { block as _b, child as _c, template as _tpl } from "ui/block";\n${templates.join("\n")}\n${body}`;
}

/** JSX's rule for white space: lines are trimmed and joined with one space. */
function clean(s) {
  const lines = s.split(/\r\n|\n|\r/);
  if (lines.length === 1) return decode(s);
  const kept = lines.map((l, i) => { if (i > 0) l = l.replace(/^[ \t]+/, ""); if (i < lines.length - 1) l = l.replace(/[ \t]+$/, ""); return l; });
  return decode(kept.filter((l) => l !== "").join(" "));
}
const names = { amp: "&", lt: "<", gt: ">", quot: '"', nbsp: "\u00a0", apos: "'" };
const decode = (s) => s.replace(/&(?:#(\d+)|#x([\da-f]+)|(\w+));/gi, (all, d, x, n) => (d ? String.fromCodePoint(+d) : x ? String.fromCodePoint(parseInt(x, 16)) : names[n] ?? all));
