// The server walk of sigx (signalxjs/core 452906f), its own lines, without the branches that
// large-table, deep-tree and small-page never take. Sections name the file they come from.
import { writeFileSync } from "velt/fs";
import { escapeHtml } from "./escape.ts";
import { SMALL_PAGE, ROWS_1K, DEEP_TREE, scoreColor, type TableRow } from "./data.ts";

// The walk with no `any` and no string-keyed record: the same vnode tree, the same copies of the
// props, the same 20-field context for each component, the same generator.
interface Props { class?: string; id?: string; href?: string; title?: string; style?: { color: string }; row?: TableRow; rows?: TableRow[]; depth?: number; branching?: number; children?: Child[] }
type Child = VNode | string;
type Kind = 'element' | 'text' | 'component';
interface VNode { kind: Kind; setup: SetupFn | null; props: Props; key: string | null; children: VNode[]; strings: string[] }
interface Slots { default?: () => Child[] }
interface SetupContext { props: Props; slots: Slots; parent: SetupContext | null }
type ViewFn = () => VNode;
type SetupFn = (ctx: SetupContext) => ViewFn;
const EMPTY_PROPS: Props = {};
const EMPTY_CHILDREN: VNode[] = [];
const NO_STRINGS: string[] = [];
function el(tag: string, props: Props, key: string | null = null): VNode {
    let cur = '<' + tag + serializeOpenTagProps(props) + '>';
    const strings: string[] = [];
    const slots: VNode[] = [];
    let text = false;
    if (props.children !== undefined) for (const c of props.children) {
        if (typeof c === 'string') { if (text) cur += '<!--t-->'; cur += escapeHtml(c); text = true; continue; }
        if (c.kind === 'element') {
            const inner = c.strings;
            cur += inner[0];
            for (let i = 0; i < c.children.length; i++) { strings.push(cur); slots.push(c.children[i]); cur = inner[i + 1]; }
        } else { strings.push(cur); slots.push(c); cur = ''; }
        text = false;
    }
    cur += '</' + tag + '>';
    strings.push(cur);
    return { kind: 'element', setup: null, props: EMPTY_PROPS, key, children: slots, strings };
}
function comp(setup: SetupFn, props: Props, key: string | null = null): VNode {
    return { kind: 'component', setup, props, key, children: EMPTY_CHILDREN, strings: NO_STRINGS };
}
let currentComponentContext: SetupContext | null = null;
function setCurrentInstance(ctx: SetupContext | null): SetupContext | null { const prev = currentComponentContext; currentComponentContext = ctx; return prev; }
class SSRContext {
    componentId = 0;
    componentStack: number[] = [];
    nextId(): number { return ++this.componentId; }
    pushComponent(id: number): void { this.componentStack.push(id); }
    popComponent(): void { this.componentStack.pop(); }
}
function createComponentState(vnode: VNode, ctx: SSRContext, parentCtx: SetupContext | null, id: number): SetupContext {
    const children = vnode.props.children;
    const slots: Slots = {};
    if (children !== undefined && children.length > 0) slots.default = () => children.slice();
    return { props: vnode.props, slots, parent: parentCtx };
}
function attr(key: string, value: string | undefined): string { return value === undefined ? '' : ` ${key}="${escapeHtml(value)}"`; }
function serializeOpenTagProps(p: Props): string {
    let props = '';
    props += attr('class', p.class);
    props += attr('id', p.id);
    props += attr('href', p.href);
    props += attr('title', p.title);
    const style = p.style;
    if (style !== undefined) props += ` style="${escapeHtml(`color:${style.color};`)}"`;
    return props;
}
interface RenderBufState { len: number; threshold: number }
function push(t: string, buf: string[], state: RenderBufState): void { buf.push(t); state.len += t.length; }
function* renderNode(vnode: VNode, ctx: SSRContext, parentCtx: SetupContext | null, buf: string[], state: RenderBufState): Generator<number, void, unknown> {
    const setup = vnode.setup;
    if (setup !== null) {
        const id = ctx.nextId();
        ctx.pushComponent(id);
        const componentCtx = createComponentState(vnode, ctx, parentCtx, id);
        const prev = setCurrentInstance(componentCtx);
        try {
            const result = setup(componentCtx)();
            if (result.children.length === 0) push(result.strings[0], buf, state);
            else yield* renderNode(result, ctx, componentCtx, buf, state);
        } finally {
            setCurrentInstance(prev);
        }
        push(`<!--$c:${id}-->`, buf, state);
        ctx.popComponent();
        if (state.len >= state.threshold) yield 0;
        return;
    }
    for (let i = 0; i < vnode.children.length; i++) {
        push(vnode.strings[i], buf, state);
        yield* renderNode(vnode.children[i], ctx, parentCtx, buf, state);
    }
    push(vnode.strings[vnode.children.length], buf, state);
}
async function renderToString(input: VNode): Promise<string> {
    const buf: string[] = [];
    const state: RenderBufState = { len: 0, threshold: Infinity };
    const gen = renderNode(input, new SSRContext(), null, buf, state);
    let result = gen.next();
    while (!result.done) result = gen.next();
    return buf.join('');
}
const Card: SetupFn = (ctx) => {
    const title = ctx.props.title ?? '';
    const slots = ctx.slots;
    return () => el('section', { class: 'card', children: [el('h2', { children: [title] }), el('div', { class: 'card-body', children: slots.default?.() })] });
};
const Row: SetupFn = (ctx) => {
    const row = ctx.props.row!;
    return () => el('tr', {
        class: row.active ? 'row active' : 'row',
        children: [
            el('td', { children: [String(row.id)] }),
            el('td', { children: [row.name] }),
            el('td', { children: [row.email] }),
            el('td', { children: [row.role] }),
            el('td', { children: [el('span', { style: { color: scoreColor(row.score) }, children: [row.score.toFixed(2)] })] }),
            el('td', { children: [row.active ? 'yes' : 'no'] })
        ]
    });
};
const Table: SetupFn = (ctx) => {
    const rows = ctx.props.rows!;
    return () => el('table', { class: 'data', children: [el('tbody', { children: rows.map((row): Child => comp(Row, { row }, String(row.id))) })] });
};
const Level: SetupFn = (ctx) => {
    const depth = ctx.props.depth!, branching = ctx.props.branching!;
    return () => el('div', {
        class: `lvl lvl-${depth}`,
        children: depth <= 1 ? ['leaf'] : Array.from({ length: branching }, (_, i): Child => comp(Level, { depth: depth - 1, branching }, String(i)))
    });
};
function smallPage(): VNode {
    return el('div', {
        id: 'app',
        children: [
            el('header', { children: [el('h1', { children: [SMALL_PAGE.title] }), el('nav', { children: SMALL_PAGE.navLinks.map((l): Child => el('a', { href: l.href, children: [l.label] }, l.href)) })] }),
            el('main', { children: SMALL_PAGE.cards.map((c, i): Child => comp(Card, { title: c.title, children: c.paragraphs.map((p, j): Child => el('p', { children: [p] }, String(j))) }, String(i))) }),
            el('footer', { children: [el('p', { children: [SMALL_PAGE.footer] })] })
        ]
    });
}
function build(scenario: string): VNode {
    if (scenario === 'small-page') return smallPage();
    if (scenario === 'large-table-1k') return comp(Table, { rows: ROWS_1K });
    return comp(Level, { depth: DEEP_TREE.depth, branching: DEEP_TREE.branching });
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
