// The server walk of sigx (signalxjs/core 452906f), its own lines, without the branches that
// large-table, deep-tree and small-page never take. Sections name the file they come from.
import { writeFileSync } from "velt/fs";
import { escapeHtml } from "./escape.ts";
import { SMALL_PAGE, ROWS_1K, DEEP_TREE, scoreColor, type TableRow } from "./data.ts";

// The same pages written by hand: typed data, each component writes its markup.
class Out { s = ""; id = 0; }
function row(o: Out, r: TableRow): void {
    const id = ++o.id;
    o.s += `<tr class="${r.active ? 'row active' : 'row'}"><td>${r.id}</td><td>${escapeHtml(r.name)}</td><td>${escapeHtml(r.email)}</td><td>${escapeHtml(r.role)}</td><td><span style="color:${scoreColor(r.score)};">${r.score.toFixed(2)}</span></td><td>${r.active ? 'yes' : 'no'}</td></tr><!--$c:${id}-->`;
}
function table(o: Out, rows: TableRow[]): void {
    const id = ++o.id;
    o.s += '<table class="data"><tbody>';
    for (const r of rows) row(o, r);
    o.s += `</tbody></table><!--$c:${id}-->`;
}
function level(o: Out, depth: number, branching: number): void {
    const id = ++o.id;
    o.s += `<div class="lvl lvl-${depth}">`;
    if (depth <= 1) o.s += 'leaf';
    else for (let i = 0; i < branching; i++) level(o, depth - 1, branching);
    o.s += `</div><!--$c:${id}-->`;
}
function card(o: Out, title: string, paragraphs: string[]): void {
    const id = ++o.id;
    o.s += `<section class="card"><h2>${escapeHtml(title)}</h2><div class="card-body">`;
    for (const p of paragraphs) o.s += `<p>${escapeHtml(p)}</p>`;
    o.s += `</div></section><!--$c:${id}-->`;
}
function build(scenario: string): string { return scenario; }
async function renderToString(scenario: string): Promise<string> {
    const o = new Out();
    if (scenario === 'large-table-1k') table(o, ROWS_1K);
    else if (scenario === 'deep-tree') level(o, DEEP_TREE.depth, DEEP_TREE.branching);
    else {
        o.s += `<div id="app"><header><h1>${escapeHtml(SMALL_PAGE.title)}</h1><nav>`;
        for (const l of SMALL_PAGE.navLinks) o.s += `<a href="${escapeHtml(l.href)}">${escapeHtml(l.label)}</a>`;
        o.s += '</nav></header><main>';
        for (const c of SMALL_PAGE.cards) card(o, c.title, c.paragraphs);
        o.s += `</main><footer><p>${escapeHtml(SMALL_PAGE.footer)}</p></footer></div>`;
    }
    return o.s;
}

async function main(): Promise<void> {
    const args = process.argv.slice(2);
    const out = args[0], scenario = args[2], warm = Number(args[3]), samples = Number(args[4]);
    const inner = args.length > 5 ? Number(args[5]) : 1;
    let html = "";
    for (let i = 0; i < warm; i++) html = await renderToString(build(scenario));
    const times: string[] = [];
    for (let i = 0; i < samples; i++) {
        const t0 = performance.now();
        for (let k = 0; k < inner; k++) html = await renderToString(build(scenario));
        times.push(((performance.now() - t0) / inner).toFixed(4));
    }
    writeFileSync(out, html);
    console.log(times.join(" "));
}
main();
