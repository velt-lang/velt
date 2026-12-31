// JSX of a render function as blocks: each JSX place is one template, made once, and an array of
// the values of its holes, in source order. A small stand-in for a compiler, on TypeScript's
// parser; esbuild calls it for .tsx. The library's side is ui/browser/block.ts.
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
const ts = createRequire(new URL("../bench/node/", import.meta.url))("typescript");

/** What a hole is: the library needs no look at the value to know how to write it. */
export const ANY = 0, TEXT = 1, ATTR = 2, HANDLER = 3, MODEL = 4;

/** `live`: holes and lists as well (model B2); without it every render compares all its holes (B1). */
export const blocksOf = (live) => ({
  name: "blocks",
  setup(build) {
    build.onLoad({ filter: /\.tsx$/ }, (args) => ({ contents: transform(args.path, readFileSync(args.path, "utf8"), live), loader: "ts" }));
  },
});
export const blocks = blocksOf(true);

export function transform(path, text, live_ = true) {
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
    holes.live = [];
    const spec = ts.isJsxFragment(n) ? ["", {}, [], children(n, holes, kinds)] : host(n, holes, kinds);
    const name = `_t${templates.length}`;
    templates.push(`const ${name} = _tpl(${JSON.stringify(spec)}, ${JSON.stringify(kinds)}${holes.live.length > 0 ? `, ${JSON.stringify(holes.live)}` : ""});`);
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
        const e = ts.isJsxExpression(a.initializer) ? a.initializer.expression : null;
        if (e && kinds[holes.length] === ATTR && isLive(e)) {
          holes.live.push(holes.length);
          holes.push(`() => (${source(e)})`);
        } else holes.push(value(a));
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
        if (isLive(c.expression)) {
          holes.live.push(holes.length);
          holes.push(`() => (${source(c.expression)})`);
        } else holes.push(each(c.expression) ?? source(c.expression));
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

  /** The function whose body `node` is in, and whether `name` is declared inside `fn`. */
  function declaredIn(fn, name) {
    let found = false;
    const names = (b) => (ts.isIdentifier(b) ? [b.text] : b.elements.flatMap((e) => (e.name ? names(e.name) : [])));
    const walk = (n) => {
      if ((ts.isVariableDeclaration(n) || ts.isParameter(n)) && names(n.name).includes(name)) found = true;
      if (ts.isFunctionDeclaration(n) && n.name?.text === name) found = true;
      ts.forEachChild(n, walk);
    };
    walk(fn);
    return found;
  }
  const functionOf = (n) => { do n = n.parent; while (n && !ts.isFunctionLike(n)); return n; };

  /**
   * May the hole run by itself, apart from the render function? It reads a signal, has no side
   * effect, and what it names lives outside the render function (a local there would be old).
   */
  function isLive(e) {
    const render = functionOf(e);
    // Only straight in a render function: `setup` returns it, so another function is around it.
    if (!live_ || !render || !ts.isArrowFunction(render) || render.parameters.length > 0 || !functionOf(render)) return false;
    let signal = false;
    const pure = (n) => {
      if (ts.isIdentifier(n)) return n.text === "undefined" || !declaredIn(render, n.text);
      if (ts.isPropertyAccessExpression(n)) { if (n.name.text === "value") signal = true; return pure(n.expression); }
      if (ts.isElementAccessExpression(n)) return pure(n.expression) && pure(n.argumentExpression);
      if (ts.isLiteralExpression(n) || [ts.SyntaxKind.TrueKeyword, ts.SyntaxKind.FalseKeyword, ts.SyntaxKind.NullKeyword].includes(n.kind)) return true;
      if (ts.isTemplateExpression(n)) return n.templateSpans.every((s) => pure(s.expression));
      if (ts.isParenthesizedExpression(n) || ts.isNonNullExpression(n)) return pure(n.expression);
      if (ts.isPrefixUnaryExpression(n)) return ![ts.SyntaxKind.PlusPlusToken, ts.SyntaxKind.MinusMinusToken].includes(n.operator) && pure(n.operand);
      if (ts.isConditionalExpression(n)) return pure(n.condition) && pure(n.whenTrue) && pure(n.whenFalse);
      if (ts.isBinaryExpression(n)) return !(n.operatorToken.kind >= ts.SyntaxKind.FirstAssignment && n.operatorToken.kind <= ts.SyntaxKind.LastAssignment) && n.operatorToken.kind !== ts.SyntaxKind.CommaToken && pure(n.left) && pure(n.right);
      return false;
    };
    return pure(e) && signal;
  }

  /**
   * `xs.map((x) => <Row key={x.k} a={x} b={name} />)`: the row is made only for an item that is
   * new or another object, or when a name from outside holds something else. A prop such as
   * `x.title` is not taken: the same object may hold another title.
   */
  function each(e) {
    if (!live_ || !ts.isCallExpression(e) || !ts.isPropertyAccessExpression(e.expression) || e.expression.name.text !== "map" || e.arguments.length !== 1) return null;
    const f = e.arguments[0];
    if (!ts.isArrowFunction(f) || f.parameters.length !== 1 || !ts.isIdentifier(f.parameters[0].name)) return null;
    let row = f.body;
    while (ts.isParenthesizedExpression(row)) row = row.expression;
    if (!ts.isJsxSelfClosingElement(row) || isHost(row)) return null;
    const item = f.parameters[0].name.text, deps = [];
    let key = null;
    for (const a of row.attributes.properties) {
      if (ts.isJsxSpreadAttribute(a)) return null;
      const v = a.initializer && ts.isJsxExpression(a.initializer) ? a.initializer.expression : null;
      if (a.name.getText(file) === "key") {
        if (!v || !ts.isPropertyAccessExpression(v) || v.expression.getText(file) !== item) return null;
        key = v.getText(file);
      } else if (v !== null && !ts.isLiteralExpression(v)) {
        if (!ts.isIdentifier(v)) return null;
        if (v.text !== item) deps.push(v.text);
      }
    }
    return key && `_e(${source(e.expression.expression)}, (${item}) => ${key}, (${item}) => ${jsx(row)}, [${deps.join(", ")}])`;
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
  return `import { block as _b, child as _c, each as _e, template as _tpl } from "ui/block";\n${templates.join("\n")}\n${body}`;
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
