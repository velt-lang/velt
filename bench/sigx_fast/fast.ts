/**
 * #379 option B prototype: SSR writers for the benchmark's four sigx components, written the way
 * a compiler would write them from each component's source (setup visible, render returns JSX).
 *
 * A writer takes the component's props typed (no `Record<string, any>` after the boundary, no
 * props accessor, no setup context, no vnodes), writes its markup into the walk's buffer as static
 * strings with the dynamic parts escaped exactly as sigx's walk escapes them, and calls its child
 * components' writers directly, allocating their ids in sigx's pre-order. A child component without
 * a writer, or one the harness forces to the fallback, renders through sigx's own walk
 * (`renderFallback`), into the same buffer and with the same id counter: fast and fallback
 * components mix in one tree and the HTML is the same bytes.
 *
 * `installFast(mixed)`: every component gets its writer, or, mixed, Row gets none (a Table's rows
 * render through sigx), and Level's writer hands every other level of the tree to sigx's walk.
 */
// Velt-only: std's escape (same five characters, same entities as sigx's escapeHtml).
import { escapeHtml } from 'velt/text';
import { jsx } from '../../packages/runtime-core/src/jsx-runtime.ts';
import { jsxSoleChild } from '../../packages/runtime-core/src/jsx-precompile.ts';
import { namedSlotFor } from '../../packages/runtime-core/src/utils/slots.ts';
import { renderFallback, type FastWriter } from '../../packages/server-renderer/src/server/render-core.ts';
import { Card, Row, Table, Level } from '../../benchmarks/src/scenarios/build-jsx.tsx';
import { scoreColor, type TableRow } from '../../benchmarks/src/scenarios/data.ts';

/** `Row`: one `<tr>`, no child components. */
function rowW(row: TableRow, w: FastWriter): void {
    w.buf.push(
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

/** `Table`: a Row per row, each with its id and marker. */
function tableW(rows: TableRow[], mixed: boolean, w: FastWriter): void {
    w.buf.push('<table class="data"><tbody>');
    for (const row of rows) {
        if (mixed) {
            w.state.lastWasText = false;
            renderFallback(jsx(Row, { row: row }, String(row.id)), w);
        } else {
            const id = w.ctx.nextId();
            rowW(row, w);
            w.buf.push('<!--$c:' + id + '-->');
        }
    }
    w.buf.push('</tbody></table>');
}

/** `Level`: a div, then `branching` child levels or the text `leaf`. */
function levelW(depth: number, branching: number, mixed: boolean, w: FastWriter): void {
    // A number's text has nothing to escape.
    w.buf.push('<div class="lvl lvl-' + depth + '">');
    if (depth <= 1) {
        w.buf.push('leaf');
    } else {
        for (let i = 0; i < branching; i++) {
            if (mixed && depth % 2 === 0) {
                // The harness's fallback: sigx's own Level (setup, context, render, vnodes).
                w.state.lastWasText = false;
                renderFallback(jsx(Level, { depth: depth - 1, branching: branching, __noFast: true }, String(i)), w);
            } else {
                const id = w.ctx.nextId();
                levelW(depth - 1, branching, mixed, w);
                w.buf.push('<!--$c:' + id + '-->');
            }
        }
    }
    w.buf.push('</div>');
}

/**
 * `Card`: its title, then its default slot. The slot is what sigx's `createComponentState` makes
 * of the children: those that fill no named slot (`namedSlotFor`, Card renders no named slot),
 * without null and booleans; Card's `{slots.default?.()}` renders them as one normalized
 * fragment (nested arrays as fragments, null/false items of those as `<!---->`), through sigx's
 * walk: they are vnodes the parent made. A function child (a render prop) is a shape this writer
 * does not handle: it declines before writing anything.
 */
function cardW(title: string, children: any, w: FastWriter): boolean {
    const items: any[] = children == null || typeof children === 'boolean'
        ? []
        : Array.isArray(children) ? children : [children];
    const slot: any[] = [];
    for (const c of items) {
        if (typeof c === 'function') return false;
        if (namedSlotFor(c)) continue;
        if (c != null && c !== false && c !== true) slot.push(c);
    }
    w.buf.push('<section class="card"><h2>' + escapeHtml(title) + '</h2><div class="card-body">');
    w.state.lastWasText = false;
    if (slot.length > 0) renderFallback(jsxSoleChild(slot), w);
    w.buf.push('</div></section>');
    w.state.lastWasText = false;
    return true;
}

/** Attach the writers (module docs). */
export function installFast(mixed: boolean): void {
    Table.__ssr = (p: Record<string, any>, w: any): boolean => {
        tableW(p.rows as TableRow[], mixed, w as FastWriter);
        return true;
    };
    if (!mixed) {
        Row.__ssr = (p: Record<string, any>, w: any): boolean => {
            rowW(p.row as TableRow, w as FastWriter);
            return true;
        };
    }
    Level.__ssr = (p: Record<string, any>, w: any): boolean => {
        levelW(p.depth as number, p.branching as number, mixed, w as FastWriter);
        return true;
    };
    Card.__ssr = (p: Record<string, any>, w: any): boolean =>
        cardW(p.title as string, p.children, w as FastWriter);
}

/** Detach every writer: the components render through sigx's walk again. */
export function uninstallFast(): void {
    Table.__ssr = undefined;
    Row.__ssr = undefined;
    Level.__ssr = undefined;
    Card.__ssr = undefined;
}

/** Whether the writers are attached, read through the typed factory and through `any`. */
export function writersAttached(): string {
    return 'typed=' + (Table.__ssr !== undefined) + ' any=' + ((Table as any).__ssr !== undefined);
}
