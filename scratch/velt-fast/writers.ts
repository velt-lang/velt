/**
 * SSR writers for the benchmark's four components (benchmarks/src/scenarios/build-jsx.tsx),
 * through `@sigx/server-renderer/server`'s Velt-only API (src/server/writers.ts). Each writes
 * what sigx's walk writes for the component: typed props, static markup, `velt/text`'s
 * `escapeHtml` (sigx's five characters and entities), child components through their writers
 * with ids in sigx's pre-order.
 *
 * `installWriters(mixed)`: every component gets its writer, or, mixed, Row gets none (a Table's
 * rows render through sigx) and every other Level declines (sigx renders it, with setup, context
 * and vnodes, and its children reach the writers again).
 */
import { escapeHtml } from 'velt/text';
import { jsx } from '../../packages/runtime-core/src/jsx-runtime.ts';
import { jsxSoleChild } from '../../packages/runtime-core/src/jsx-precompile.ts';
import { namedSlotFor } from '../../packages/runtime-core/src/utils/slots.ts';
import {
    ssrWriter,
    removeSsrWriter,
    renderFallback,
    writeChild,
    type SsrWriter
} from '../../packages/server-renderer/src/server/writers.ts';
import { Card, Row, Table, Level } from '../../benchmarks/src/scenarios/build-jsx.tsx';
import { scoreColor, type TableRow } from '../../benchmarks/src/scenarios/data.ts';

type RowProps = { row: TableRow };
type LevelProps = { depth: number; branching: number };

/** `Row`: one `<tr>`, no child components. */
function rowW(p: RowProps, w: SsrWriter): void {
    const row = p.row;
    w.write(
        (row.active ? '<tr class="row active"><td>' : '<tr class="row"><td>') +
        escapeHtml(String(row.id)) + '</td><td>' +
        escapeHtml(row.name) + '</td><td>' +
        escapeHtml(row.email) + '</td><td>' +
        escapeHtml(row.role) + '</td><td><span style="' +
        escapeHtml('color:' + scoreColor(row.score) + ';') + '">' +
        escapeHtml(row.score.toFixed(2)) + '</span></td><td>' +
        (row.active ? 'yes' : 'no') + '</td></tr>'
    );
}

/** `Table`: a Row per row. */
function tableW(rows: TableRow[], mixed: boolean, w: SsrWriter): void {
    w.write('<table class="data"><tbody>');
    for (const row of rows) {
        if (mixed) {
            renderFallback(jsx(Row, { row: row }, String(row.id)), w);
        } else {
            writeChild(w, Row, { row: row }, rowW, String(row.id));
        }
    }
    w.write('</tbody></table>');
}

/** `Level`: a div, then `branching` child levels or the text `leaf`. */
function levelW(p: LevelProps, w: SsrWriter): void {
    // A number's text has nothing to escape.
    w.write('<div class="lvl lvl-' + p.depth + '">');
    if (p.depth <= 1) {
        w.write('leaf');
    } else {
        for (let i = 0; i < p.branching; i++) {
            if (mixedLevels && p.depth % 2 === 0) {
                // sigx's own Level (its writer declines on __noFast).
                renderFallback(jsx(Level, { depth: p.depth - 1, branching: p.branching, __noFast: true }, String(i)), w);
            } else {
                writeChild(w, Level, { depth: p.depth - 1, branching: p.branching }, levelW, String(i));
            }
        }
    }
    w.write('</div>');
}

let mixedLevels = false;

/**
 * `Card`: its title, then its default slot, as sigx's `createComponentState` makes it: the
 * children that fill no named slot (`namedSlotFor`), without null and booleans, rendered as one
 * normalized child through sigx's walk. A function child (a render prop) is a shape this writer
 * leaves to sigx: it declines before writing.
 */
function cardW(title: string, children: any, w: SsrWriter): boolean {
    const items: any[] = children == null || typeof children === 'boolean'
        ? []
        : Array.isArray(children) ? children : [children];
    const slot: any[] = [];
    for (const c of items) {
        if (typeof c === 'function') return false;
        if (namedSlotFor(c)) continue;
        if (c != null && c !== false && c !== true) slot.push(c);
    }
    w.write('<section class="card"><h2>' + escapeHtml(title) + '</h2><div class="card-body">');
    if (slot.length > 0) renderFallback(jsxSoleChild(slot), w);
    w.write('</div></section>');
    return true;
}

/** Attach the writers (module docs). */
export function installWriters(mixed: boolean): void {
    mixedLevels = mixed;
    ssrWriter(Table, (p: Record<string, any>, wa: any): boolean => {
        const w = wa as SsrWriter;
        tableW(p.rows as TableRow[], mixed, w);
        return true;
    });
    if (mixed) {
        removeSsrWriter(Row);
    } else {
        ssrWriter(Row, (p: Record<string, any>, wa: any): boolean => {
        const w = wa as SsrWriter;
            rowW({ row: p.row as TableRow }, w);
            return true;
        });
    }
    ssrWriter(Level, (p: Record<string, any>, wa: any): boolean => {
        const w = wa as SsrWriter;
        if (p.__noFast) return false;
        levelW({ depth: p.depth as number, branching: p.branching as number }, w);
        return true;
    });
    ssrWriter(Card, (p: Record<string, any>, w: any): boolean =>
        cardW(p.title as string, p.children, w as SsrWriter));
}

/** Detach every writer: the components render through sigx's walk again. */
export function removeWriters(): void {
    removeSsrWriter(Table);
    removeSsrWriter(Row);
    removeSsrWriter(Level);
    removeSsrWriter(Card);
}
