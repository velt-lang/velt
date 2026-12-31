// What n components weigh as script, minified and gzipped, library included: five kinds of
// component in turn, each with words, classes and fields of its own. B's blocks and Solid from
// their source; the direct output from a pattern written by hand for each kind (contract/out.js).
// usage: node weight.mjs [n…]
import babel from "@babel/core";
import { build } from "esbuild";
import { gzipSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { blocks } from "../b/transform.mjs";
const at = (p) => new URL(p, import.meta.url).pathname;
const words = "account address amount archive author balance basket board branch budget button calendar campaign card category channel city client color comment company contact contract country coupon course customer date delivery department deposit detail device discount document download driver email employee entry event expense feature field figure filter folder format gallery group guest history holiday hotel image invoice island issue item journal label language lesson letter level library license limit location machine manager margin market member message method minute month network note number object offer office option order origin owner page partner payment period person phone photo picture place plan player policy position price printer product profile project quarter question rating reason receipt record region rental report request reserve result review route sample schedule school season section seller service session setting shipment shop signal source stage station status stock store street student subject summary supplier supply table target task team ticket title topic total tour trade training transfer travel trial unit update user value vehicle vendor version video village visit volume voucher warehouse website week window worker".split(" ");
const Up = (s) => s[0].toUpperCase() + s.slice(1);
let seed = 11;
const w = () => words[(seed = (seed * 48271) % 2147483647) % words.length];

function one(i) {
  const N = `${Up(w())}${Up(w())}${i}`, [a, b, c, cls, x, y, z] = [`${w()}A`, `${w()}B`, `${w()}C`, w(), w(), w(), w()];
  const kinds = [
    // Shows its props.
    () => ({
      props: `{ ${a}: string; ${b}: string; ${c}: number }`,
      b: `return () => <article class="${cls}-card"><h3>{props.${a}}</h3><p class="${x}">{props.${b}}</p><footer>${Up(y)} {props.${c}} ${z}</footer></article>;`,
      solid: `return <article class="${cls}-card"><h3>{props.${a}}</h3><p class="${x}">{props.${b}}</p><footer>${Up(y)} {props.${c}} ${z}</footer></article>;`,
      html: `<article class="${cls}-card"><h3> </h3><p class="${x}"> </p><footer> </footer></article>`,
      init: ``, make: `const h=e.firstChild,p=h.nextSibling;this.a=h.firstChild;this.b=p.firstChild;this.c=p.nextSibling.firstChild;`,
      patch: `if(c&1)text(this.a,this.${a});if(c&2)text(this.b,this.${b});if(c&4)text(this.c,\`${Up(y)} \${this.${c}} ${z}\`);`, names: [a, b, c],
      table: `[0,"00",1,i=>i.a],[0,"10",2,i=>i.b],[0,"20",4,i=>\`${Up(y)} \${i.c} ${z}\`]`, start: `(i,a,b,c)=>{i.a=a;i.b=b;i.c=c}`,
    }),
    // A counter.
    () => ({
      props: `{ ${a}: number }`,
      b: `const ${x} = signal(props.${a}); return () => <div class="${cls}"><span>${Up(y)}: {${x}.value}</span><button onClick={() => { ${x}.value += 1; }}>${Up(z)}</button></div>;`,
      solid: `const [${x}, set${Up(x)}] = createSignal(props.${a}); return <div class="${cls}"><span>${Up(y)}: {${x}()}</span><button onClick={() => set${Up(x)}(${x}() + 1)}>${Up(z)}</button></div>;`,
      html: `<div class="${cls}"><span> </span><button>${Up(z)}</button></div>`,
      init: `this.${x}_=${a};`, make: `const s=e.firstChild;this.a=s.firstChild;on(s.nextSibling,"click",()=>{this.${x}_+=1;mark(this,2)});`,
      patch: `if(c&2)text(this.a,\`${Up(y)}: \${this.${x}_}\`);`, names: [a],
      table: `[0,"00",2,i=>\`${Up(y)}: \${i.b}\`],[2,"1",0,i=>{i.b+=1;mark(i,2)},"click"]`, start: `(i,a)=>{i.a=i.b=a}`,
    }),
    // Opens and closes.
    () => ({
      props: `{ ${a}: string; ${b}: string }`,
      b: `const ${x} = signal(false); return () => <section class={${x}.value ? "${cls} open" : "${cls}"}><h2 onClick={() => { ${x}.value = !${x}.value; }}>{props.${a}}</h2>{${x}.value ? <p class="${y}">{props.${b}}</p> : null}</section>;`,
      solid: `const [${x}, set${Up(x)}] = createSignal(false); return <section class={${x}() ? "${cls} open" : "${cls}"}><h2 onClick={() => set${Up(x)}(!${x}())}>{props.${a}}</h2>{${x}() ? <p class="${y}">{props.${b}}</p> : null}</section>;`,
      html: `<section class="${cls}"><h2> </h2><!></section>`, more: `<p class="${y}"> </p>`,
      init: `this.${x}_=false;`,
      make: `const h=e.firstChild;this.a=h.firstChild;on(h,"click",()=>{this.${x}_=!this.${x}_;mark(this,4)});this.w={shown:null,end:h.nextSibling};this.q=piece(this,p=>{const e=clone(u);p.a=e.firstChild;return e},(p,c)=>{if(c&2)text(p.a,this.${b})});`,
      patch: `if(c&1)text(this.a,this.${a});if(c&4)attr(this.e,"class",this.${x}_?"${cls} open":"${cls}"),choose(this.w,this.${x}_?this.q:null);patchPieces(this,c);`, names: [a, b],
      table: `[1,"",4,i=>i.c?"${cls} open":"${cls}","class"],[0,"00",1,i=>i.a],[2,"0",0,i=>{i.c=!i.c;mark(i,4)},"click"],[3,"1",6,i=>i.c?u:null]`, row: `part('<p class="${y}"> </p>',null,[0,"0",2,i=>i.b])`, start: `(i,a,b)=>{i.a=a;i.b=b;i.c=!1}`,
    }),
    // A list.
    () => ({
      props: `{ ${a}: { id: number; ${b}: string }[] }`,
      b: `return () => <ul class="${cls}">{props.${a}.map((r) => <li key={r.id} class="${x}">{r.${b}}</li>)}</ul>;`,
      solid: `return <ul class="${cls}"><For each={props.${a}}>{(r) => <li class="${x}">{r.${b}}</li>}</For></ul>;`,
      html: `<ul class="${cls}"></ul>`, more: `<li class="${x}"> </li>`,
      init: ``, make: `this.r=[];`,
      patch: `if(c&1)this.r=each(this.e,this.r,this.${a},r=>r.id,r=>{const e=clone(u);e.firstChild.data=r.${b};return{key:r.id,el:e,r}},(o,r)=>{if(o.r!==r){o.r=r;text(o.el.firstChild,r.${b})}});`, names: [a],
      table: `[4,"",2,i=>i.a,r=>r.id,u]`, row: `part('<li class="${x}"> </li>',null,[0,"0",1,(i,r)=>r.item.${b}])`, start: `(i,a)=>{i.a=a}`,
    }),
    // A field with a message.
    () => ({
      props: `{ ${a}: string }`,
      b: `const ${x} = signal(""); return () => <label class="${cls}">{props.${a}}<input value={${x}.value} onInput={(e) => { ${x}.value = e.currentTarget.value; }} /><small>{${x}.value.length < 3 ? "${Up(y)} is too short" : "${Up(z)}"}</small></label>;`,
      solid: `const [${x}, set${Up(x)}] = createSignal(""); return <label class="${cls}">{props.${a}}<input value={${x}()} onInput={(e) => set${Up(x)}(e.currentTarget.value)} /><small>{${x}().length < 3 ? "${Up(y)} is too short" : "${Up(z)}"}</small></label>;`,
      html: `<label class="${cls}"> <input><small> </small></label>`,
      init: `this.${x}_="";`, make: `const t=this.a=e.firstChild,i=t.nextSibling;this.b=i;this.d=i.nextSibling.firstChild;on(i,"input",e=>{this.${x}_=e.currentTarget.value;mark(this,2)});`,
      patch: `if(c&1)text(this.a,this.${a});if(c&2)value(this.b,this.${x}_),text(this.d,this.${x}_.length<3?"${Up(y)} is too short":"${Up(z)}");`, names: [a],
      table: `[0,"0",1,i=>i.a],[5,"1",2,i=>i.b],[2,"1",0,(i,e)=>{i.b=e.target.value;mark(i,2)},"input"],[0,"20",2,i=>i.b.length<3?"${Up(y)} is too short":"${Up(z)}"]`, start: `(i,a)=>{i.a=a;i.b=""}`,
    }),
  ];
  const k = kinds[i % 5]();
  return {
    b: `export const ${N} = component<${k.props}>((props) => { ${k.b} });`,
    solid: `export function ${N}(props: ${k.props}) { ${k.solid} }`,
    table: `${k.row ? `const u${i}=${k.row};` : ""}export const ${N}=part(${JSON.stringify(k.html)},${k.start},${k.table.replace(/\bu\b/, `u${i}`)});`,
    direct: `const t${i}=template(${JSON.stringify(k.html)});${k.more ? `const u${i}=template(${JSON.stringify(k.more)});` : ""}
export class ${N} extends Part{constructor(${k.names}){super();${k.names.map((n) => `this.${n}=${n};`).join("")}${k.init}const e=this.e=clone(t${i});${k.make.replaceAll("clone(u)", `clone(u${i})`)}this.patch(-1)}patch(c){${k.patch.replaceAll("clone(u)", `clone(u${i})`)}}}`,
  };
}
/** The same shape without HTML, for any renderer (contract/loop.js): `li.name(b(_) _ 0)`, `_` a text, `0` a place. */
function neutral(html) {
  let i = 0;
  const kids = () => {
    const out = [];
    while (i < html.length && !html.startsWith("</", i)) out.push(node());
    return out;
  };
  const node = () => {
    if (html.startsWith("<!>", i)) return (i += 3), "0";
    if (html[i] !== "<") {
      const from = i;
      while (i < html.length && html[i] !== "<") i++;
      const t = html.slice(from, i);
      return t === " " ? "_" : `'${t}'`;
    }
    const m = /^<(\w+)(?: class="([^"]*)")?>/.exec(html.slice(i));
    i += m[0].length;
    if (m[1] === "input") return "input";
    const inner = kids();
    i += m[1].length + 3;
    return m[1] + (m[2] ? `.${m[2]}` : "") + (inner.length > 0 ? `(${inner.join(" ")})` : "");
  };
  return node();
}
const dir = at("../out/weight/");
mkdirSync(dir, { recursive: true });
const solid = { name: "solid", setup(b) { b.onLoad({ filter: /solid.*\.tsx$/ }, async (a) => ({ loader: "js", contents: (await babel.transformFileAsync(a.path, { configFile: false, presets: ["babel-preset-solid", "@babel/preset-typescript"] })).code })); } };
const head = {
  b: `import { component, mount, signal } from "ui";\n`,
  solid: `import { createSignal, For } from "solid-js";\nimport { render } from "solid-js/web";\n`,
  direct: `import { attr, choose, clone, mark, on, patchPieces, piece, template, text } from "${at("contract/live.js")}";\nimport { each } from "${at("browser/rt.js")}";\nconst value=(n,v)=>{if(n.value!==v)n.value=v};class Part{changed=0;ended=false;depth=1;pieces=new Set()}\n`,
};
head.table = `import { part, mark, make } from "${at("contract/table.js")}";\n`;
head.neutral = `import { part, mark, make } from "${at("contract/loop.js")}";\nimport { page } from "${at("contract/renderers.js")}";\n`;
const start = { neutral: "make as start, page", table: "make as start", b: "mount as start", solid: "render as start", direct: "mark as start" };
console.log("components | B, blocks | Solid | direct output (by hand) | table output (by hand) | table with neutral shapes (by hand): minified, gzip");
for (const n of process.argv.length > 2 ? process.argv.slice(2).map(Number) : [0, 20, 200, 1000]) {
  seed = 11;
  const all = Array.from({ length: n }, (_, i) => one(i)), row = [];
  for (const form of ["b", "solid", "direct", "table", "neutral"]) {
    const file = `${dir}${form}.${form === "b" || form === "solid" ? "tsx" : "js"}`;
    writeFileSync(file, `${head[form]}${all.map((x) => (form === "neutral" ? x.table.replace(/part\((["'])(.*?[^\\])\1,/g, (_, q, h) => `part(${JSON.stringify(neutral(h.replaceAll("\\\"", "\"")))},`) : x[form])).join("\n")}\nexport { ${start[form]} };\n`);
    const r = await build({ entryPoints: [file], bundle: true, minify: true, write: false, format: "esm", target: "es2022", define: { __DEV__: "false" }, nodePaths: [at("node_modules")], conditions: ["production"],
      plugins: form === "b" ? [blocks] : form === "solid" ? [solid] : [], ...(form === "b" ? { alias: { "ui/block": at("../b/ui/browser/block.ts"), ui: at("../b/ui/browser/index.ts") } } : {}) });
    row.push(`${r.outputFiles[0].contents.length} ${gzipSync(r.outputFiles[0].contents, { level: 9 }).length}`);
  }
  console.log([n, ...row].join(" | "));
}
