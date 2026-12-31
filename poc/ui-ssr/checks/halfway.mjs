// A component that fails after half of its markup is written: no page has the half. usage: halfway.mjs <url of bench server>
import assert from "node:assert/strict";
const get = async (p) => { const r = await fetch(`${process.argv[2]}/test/fails/${p}`); return [r.status, await r.text()]; };
const [status, page] = await get("page");
assert.equal(status, 500);
assert.ok(!page.includes("first half") && !page.includes("Whole"));
for (const p of ["waited", "late"]) {
  const [status, html] = await get(p);
  assert.equal(status, 200);
  assert.ok(!html.includes("half"), html);
  assert.match(html, p === "late" ? /<b>This part could not be loaded.<\/b>/ : /<p class="error">This part could not be loaded.<\/p>/);
  assert.match(html, /<h1>Whole<\/h1>.*<footer>end<\/footer>/);
}
console.log("halfway: the page itself fails as a 500 with nothing of it; failed content is replaced whole, waited for and late");
