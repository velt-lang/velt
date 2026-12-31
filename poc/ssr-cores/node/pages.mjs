// The twin of render/pages.velt and render/data.velt, for the byte check and the comparison with Node.
export function makeData() {
  const rows = [];
  for (let i = 0; i < 1000; i++) {
    rows.push({
      id: i,
      name: `Customer number ${i} of the northern region`,
      email: `customer.${i}@mail.northern-region.example.com`,
      note:
        i % 10 == 3
          ? `Asked for "gift wrap" & a card <${i}> on the parcel`
          : `Delivered to the front door on day ${i}, nothing to add`,
      cents: (i * 7919) % 100000,
    });
  }
  const tree = { label: "The root of the whole deep tree, level 0", children: [] };
  let at = tree;
  for (let level = 1; level <= 200; level++) {
    for (let k = 0; k < 3; k++) {
      at.children.push({ label: `Leaf ${k} beside the branch of level ${level}`, children: [] });
    }
    const next = { label: `The branch that goes on down at level ${level}`, children: [] };
    at.children.push(next);
    at = next;
  }
  return { rows, tree };
}

const SPECIAL = /[&<>"']/;
const NAMES = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
const text = (s) => (SPECIAL.test(s) ? s.replace(/[&<>"']/g, (c) => NAMES[c]) : s);
const money = (c) => `${Math.trunc(c / 100)}${c % 100 < 10 ? ".0" : "."}${c % 100}`;
const head = (title) =>
  `<!DOCTYPE html><html><head><meta charset="utf-8"><title>${title}</title><link rel="stylesheet" href="/app.css"></head><body>`;
const row = (r) =>
  `<tr class="row"><td>${r.id}</td><td>${text(r.name)}</td><td>${text(r.email)}</td><td>${text(r.note)}</td><td>${money(r.cents)}</td></tr>`;

export function small(d, n) {
  let out = head("Small page");
  out += '<header><h1>Orders</h1><nav><a href="/">Home</a><a href="/orders">Orders</a>';
  out += '<a href="/stock">Stock</a><a href="/people">People</a><a href="/help">Help</a>';
  out += `</nav></header><main><p>Page ${n}</p><table><tbody>`;
  for (let k = 0; k < 3; k++) out += row(d.rows[(n + k) % 1000]);
  return out + "</tbody></table></main></body></html>";
}

export function table(d) {
  let out = head("Table");
  out += "<table><thead><tr><th>Id</th><th>Name</th><th>Mail</th><th>Note</th><th>Sum</th></tr></thead><tbody>";
  for (const r of d.rows) out += row(r);
  return out + "</tbody></table></body></html>";
}

function branch(b) {
  let out = b.children.length > 0 ? '<li class="open"><span>' : "<li><span>";
  out += text(b.label) + "</span>";
  if (b.children.length > 0) {
    out += "<ul>";
    for (const c of b.children) out += branch(c);
    out += "</ul>";
  }
  return out + "</li>";
}

export const tree = (d) => head("Tree") + "<ul>" + branch(d.tree) + "</ul></body></html>";

export const page = (name, d, n) =>
  name == "small" ? small(d, n % 1000) : name == "table" ? table(d) : tree(d);

if (process.argv[2] == "print") {
  console.log(page(process.argv[3], makeData(), 1));
}
if (process.argv[2] == "bench") {
  const [name, ms] = [process.argv[3], Number(process.argv[4])];
  const d = makeData();
  let n = 0;
  let bytes = 0;
  for (let i = 0; i < (name == "small" ? 20000 : 200); i++) bytes += Buffer.from(page(name, d, i)).length;
  const begin = performance.now();
  while (performance.now() - begin < ms) {
    // Written out as bytes: a string of many pieces alone would not have been joined yet.
    for (let i = 0; i < (name == "small" ? 64 : 1); i++) bytes += Buffer.from(page(name, d, n++)).length;
  }
  console.log(((n * 1000) / (performance.now() - begin)).toFixed(1));
}
