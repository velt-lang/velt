// The server walk of sigx (signalxjs/core 452906f), its own lines, without the branches that
// large-table, deep-tree and small-page never take. Sections name the file they come from.
import { writeFileSync } from "velt/fs";
import { escapeHtml } from "./escape.ts";
import { SMALL_PAGE, ROWS_1K, DEEP_TREE, scoreColor, type TableRow } from "./data.ts";

// The walk with no `any` and no string-keyed record: the same vnode tree, the same copies of the
// props, the same 20-field context for each component, the same generator.
const VOID_ELEMENTS = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']);
interface Props { class?: string; id?: string; href?: string; title?: string; style?: { color: string }; row?: TableRow; rows?: TableRow[]; depth?: number; branching?: number; children?: Child[] }
type Child = VNode | string;
type Kind = 'element' | 'text' | 'component';
interface VNode { kind: Kind; tag: string; setup: SetupFn | null; props: Props; key: string | null; children: VNode[]; dom: string | null; text: string }
interface Slots { default?: () => Child[] }
interface Ssr { isServer: boolean; isHydrating: boolean; _ctx: SSRContext }
interface SetupContext {
    el: string | null; signal: () => void; props: Props; slots: Slots; emit: () => void; parent: SetupContext | null;
    onMounted: () => void; onUnmounted: () => void; onCreated: () => void; onUpdated: () => void; expose: () => void;
    renderFn: ViewFn | null; update: () => void; ssr: Ssr; _ssrLoads: Promise<void>[]; __ssrCtx: SSRContext; __ssrId: number;
    _useAsync: () => void; _useStream: () => void; $sigxB: string | undefined;
}
type ViewFn = () => VNode;
type SetupFn = (ctx: SetupContext) => ViewFn;
const EMPTY_PROPS: Props = {};
const EMPTY_CHILDREN: VNode[] = [];
function createTextVNode(text: string): VNode { return { kind: 'text', tag: '', setup: null, props: EMPTY_PROPS, key: null, children: EMPTY_CHILDREN, dom: null, text }; }
function normalizeChild(c: Child): VNode { return typeof c === 'string' ? createTextVNode(c) : c; }
function el(tag: string, props: Props, key: string | null = null): VNode {
    const rest: Props = { ...props };
    const children = rest.children;
    rest.children = undefined;
    return { kind: 'element', tag, setup: null, props: rest, key, children: children === undefined ? [] : children.map(normalizeChild), dom: null, text: '' };
}
function comp(setup: SetupFn, props: Props, key: string | null = null): VNode {
    const componentProps: Props = { ...props };
    return { kind: 'component', tag: '', setup, props: componentProps, key, children: EMPTY_CHILDREN, dom: null, text: '' };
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
const NOOP = () => { };
function createComponentState(vnode: VNode, ctx: SSRContext, parentCtx: SetupContext | null, id: number): SetupContext {
    const propsData: Props = { ...vnode.props };
    const children = propsData.children;
    propsData.children = undefined;
    const propsWithModels: Props = { ...propsData };
    const defaultChildren: Child[] = [];
    if (children !== undefined) for (const child of children) defaultChildren.push(child);
    const slots: Slots = {};
    if (defaultChildren.length > 0) slots.default = () => defaultChildren.slice();
    const ssrLoads: Promise<void>[] = [];
    const ssrHelper: Ssr = { isServer: true, isHydrating: false, _ctx: ctx };
    return {
        el: null, signal: NOOP, props: propsWithModels, slots, emit: NOOP, parent: parentCtx,
        onMounted: NOOP, onUnmounted: NOOP, onCreated: NOOP, onUpdated: NOOP, expose: NOOP, renderFn: null, update: NOOP,
        ssr: ssrHelper, _ssrLoads: ssrLoads, __ssrCtx: ctx, __ssrId: id, _useAsync: NOOP, _useStream: NOOP, $sigxB: undefined
    };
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
interface RenderBufState { len: number; threshold: number; lastWasText: boolean }
function syncSubtreeWorker(vnode: VNode, buf: string[], state: RenderBufState): boolean {
    if (vnode.kind === 'text') {
        if (state.lastWasText) { buf.push('<!--t-->'); state.len += 8; }
        const s = escapeHtml(vnode.text);
        buf.push(s);
        state.len += s.length;
        state.lastWasText = true;
        return true;
    }
    if (vnode.kind === 'element') {
        const tagName = vnode.tag;
        const props = serializeOpenTagProps(vnode.props);
        state.lastWasText = false;
        const openTag = `<${tagName}${props}>`;
        buf.push(openTag);
        state.len += openTag.length;
        if (VOID_ELEMENTS.has(tagName)) return true;
        for (const child of vnode.children) { if (!syncSubtreeWorker(child, buf, state)) return false; }
        const closeTag = `</${tagName}>`;
        buf.push(closeTag);
        state.len += closeTag.length;
        state.lastWasText = false;
        return true;
    }
    return false;
}
function renderSyncSubtree(element: VNode, buf: string[], state: RenderBufState): boolean {
    const mark = buf.length;
    const lenMark = state.len;
    const textMark = state.lastWasText;
    if (syncSubtreeWorker(element, buf, state)) return true;
    buf.length = mark;
    state.len = lenMark;
    state.lastWasText = textMark;
    return false;
}
function* renderNode(vnode: VNode, ctx: SSRContext, parentCtx: SetupContext | null, buf: string[], state: RenderBufState): Generator<number, void, unknown> {
    const setup = vnode.setup;
    if (setup !== null) {
        const id = ctx.nextId();
        ctx.pushComponent(id);
        const componentCtx = createComponentState(vnode, ctx, parentCtx, id);
        const prev = setCurrentInstance(componentCtx);
        try {
            const renderFn = setup(componentCtx);
            if (componentCtx._ssrLoads.length > 0) yield 1;
            const result = renderFn();
            if (!renderSyncSubtree(result, buf, state)) yield* renderNode(result, ctx, componentCtx, buf, state);
        } finally {
            setCurrentInstance(prev);
        }
        const marker = `<!--$c:${id}-->`;
        buf.push(marker);
        state.len += marker.length;
        state.lastWasText = false;
        ctx.popComponent();
        if (state.len >= state.threshold) yield 0;
        return;
    }
    const tagName = vnode.tag;
    const props = serializeOpenTagProps(vnode.props);
    state.lastWasText = false;
    const openTag = `<${tagName}${props}>`;
    buf.push(openTag);
    state.len += openTag.length;
    for (const child of vnode.children) {
        if (!renderSyncSubtree(child, buf, state)) yield* renderNode(child, ctx, parentCtx, buf, state);
        else if (state.len >= state.threshold) yield 0;
    }
    const closeTag = `</${tagName}>`;
    buf.push(closeTag);
    state.len += closeTag.length;
    state.lastWasText = false;
}
async function renderToString(input: VNode): Promise<string> {
    const buf: string[] = [];
    const state: RenderBufState = { len: 0, threshold: Infinity, lastWasText: false };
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
