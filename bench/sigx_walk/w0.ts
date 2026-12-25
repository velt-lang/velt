// The server walk of sigx (signalxjs/core 452906f), its own lines, without the branches that
// large-table, deep-tree and small-page never take. Sections name the file they come from.
import { writeFileSync } from "velt/fs";
import { escapeHtml } from "./escape.ts";
import { SMALL_PAGE, ROWS_1K, DEEP_TREE, scoreColor, type TableRow } from "./data.ts";

// ---- vnode-brand.ts, normalize-key.ts, is-component.ts, model.ts, computed.ts, collections.ts, directives.ts
const VNODE: unique symbol = Symbol('sigx:vnode');
function isVNode(v: object): boolean { return (v as any)[VNODE] === true; }
function normalizeKey(k: unknown): string | null { return k == null ? null : typeof k === 'string' ? k : String(k); }
interface ComponentLike { __setup: Function; __name?: string }
function isComponent(type: unknown): type is ComponentLike { return typeof type === 'function' && '__setup' in type; }
const MODEL_SYMBOL = Symbol.for('sigx.model');
function isModel(value: unknown): boolean { return value !== null && typeof value === "object" && MODEL_SYMBOL in value && (value as any)[MODEL_SYMBOL] === true; }
const ComputedSymbol = Symbol('computed');
function isComputed(value: unknown): boolean { return value !== null && typeof value === 'object' && ComputedSymbol in value; }
const reactiveToRaw = new WeakMap<object, object>();
function toRaw<T>(observed: T): T {
    if (!observed || (typeof observed !== 'object' && typeof observed !== 'function')) return observed;
    let raw = reactiveToRaw.get(observed as object);
    while (raw) { observed = raw as T; raw = reactiveToRaw.get(raw); }
    return observed;
}

// ---- jsx-runtime.ts
type VNode = {
    type: string | symbol | Function;
    props: Record<string, any>;
    key: string | number | null;
    children: VNode[];
    dom: any | null;
    text?: string | number;
    strings?: string[];
    parent?: VNode | null;
    cleanup?: () => void;
};
type JSXChild = VNode | string | number | boolean | null | undefined | JSXChild[];
type JSXChildren = JSXChild;
type JSXElement = VNode | string | number | boolean | null;
interface JSXProps { children?: JSXChildren; [key: string]: any }
const Fragment = Symbol.for('sigx.Fragment');
const Text = Symbol.for('sigx.Text');
const Comment = Symbol.for('sigx.Comment');
const Template = Symbol.for('sigx.Template');
const EMPTY_PROPS: Record<string, any> = {};
const EMPTY_CHILDREN: VNode[] = [];
function createCommentVNode(): VNode {
    return { type: Comment, props: EMPTY_PROPS, key: null, children: EMPTY_CHILDREN, dom: null, [VNODE]: true } as VNode;
}
function createTextVNode(text: string | number): VNode {
    return { type: Text, props: EMPTY_PROPS, key: null, children: EMPTY_CHILDREN, dom: null, text, [VNODE]: true } as VNode;
}
function normalizeChildren(children: JSXChildren): VNode[] {
    if (children == null || children === false || children === true) return [];
    if (isComputed(children)) return normalizeChildren((children as any).value as JSXChild);
    if (typeof children === 'string' || typeof children === 'number') return [createTextVNode(children)];
    if (Array.isArray(children)) return children.map(normalizeChild);
    if (typeof children === 'object' && isVNode(children as VNode)) return [children as VNode];
    return [];
}
function normalizeChild(c: JSXChild): VNode {
    for (;;) {
        if (c == null || c === false || c === true) return createCommentVNode();
        if (typeof c === 'string' || typeof c === 'number') return createTextVNode(c);
        if (isComputed(c)) { c = (c as any).value as JSXChild; continue; }
        if (Array.isArray(c)) {
            return { type: Fragment, props: EMPTY_PROPS, key: null, children: normalizeChildren(c), dom: null, [VNODE]: true } as VNode;
        }
        if (typeof c === 'object' && isVNode(c as VNode)) return c as VNode;
        return createCommentVNode();
    }
}
//@jsx
function jsx(type: string | Function | symbol, props: JSXProps | null, key?: string): JSXElement {
    const isComponentType = isComponent(type);
    let needsModelProcessing = false;
    if (props) {
        for (const propKey in props) {
            if (propKey === 'model' || propKey.startsWith('model:')) { needsModelProcessing = true; break; }
        }
    }
    if (needsModelProcessing) throw new Error("model");
    if (isComponentType) {
        const componentProps: Record<string, any> = props ? { ...props } : {};
        if (!('children' in componentProps)) componentProps.children = undefined;
        return {
            type: type as Function,
            props: componentProps,
            key: normalizeKey(key ?? componentProps.key),
            children: EMPTY_CHILDREN,
            dom: null,
            [VNODE]: true
        } as VNode;
    }
    if (typeof type === 'function' && (type as any) !== Fragment) return (type as Function)(props);
    const { children, ...rest } = (props || {});
    let hasProps = false;
    for (const _k in rest) { hasProps = true; break; }
    return {
        type: type as string | symbol,
        props: hasProps ? rest : EMPTY_PROPS,
        key: normalizeKey(key ?? rest.key),
        children: normalizeChildren(children),
        dom: null,
        [VNODE]: true
    } as VNode;
}
//@endjsx

// ---- html.ts
const kebabCache: Record<string, string> = Object.create(null);
function camelToKebab(str: string): string {
    if (str.startsWith('--')) return str;
    return kebabCache[str] ||= str.replace(/([a-z])([A-Z])/g, '$1-$2').toLowerCase();
}
function stringifyStyle(style: Record<string, any>): string {
    let ret = '';
    for (const key in style) {
        const value = style[key];
        if (value != null && value !== '') ret += `${camelToKebab(key)}:${value};`;
    }
    return ret;
}
function renderAttr(key: string, value: any): string {
    if (key === 'children' || key === 'key' || key === 'ref') return '';
    if (key.startsWith('client:')) return '';
    if (key.startsWith('use:')) return '';
    if (key === 'modelModifiers') return '';
    if (isModel(value)) return '';
    if (value == null || value === false) return '';
    if (key === 'style') {
        const styleString = typeof value === 'object' ? stringifyStyle(value) : String(value);
        return ` style="${escapeHtml(styleString)}"`;
    }
    if (key === 'className') return ` class="${escapeHtml(typeof value === 'string' ? value : String(value))}"`;
    if (key.startsWith('on')) return '';
    if (value === true) return ` ${key}`;
    return ` ${key}="${escapeHtml(typeof value === 'string' ? value : String(value))}"`;
}

// ---- props-accessor.ts, component-props.ts, slots.ts, component.ts
function unwrapVNodeValue<T>(v: T): T {
    if (v && typeof v === 'object') {
        const raw = toRaw(v as object) as any;
        if (isVNode(raw)) return raw;
        if (Array.isArray(raw) && raw.length > 0 && raw[0] && typeof raw[0] === 'object' && isVNode(raw[0])) return raw as T;
    }
    return v;
}
//@accessor
function createPropsAccessor(reactiveProps: Record<string, any>): any {
    const handler: ProxyHandler<Record<string, any>> = {
        get(target, key: string | symbol) {
            if (typeof key === 'symbol') return undefined;
            return unwrapVNodeValue((target as any)[key]);
        },
        has(target, key: string | symbol) {
            if (typeof key === 'symbol') return false;
            return key in target;
        },
        ownKeys(target) { return Object.keys(target); },
        getOwnPropertyDescriptor(target, key: string | symbol) {
            if (typeof key === 'symbol') return undefined;
            if (key in target) return { enumerable: true, configurable: true, writable: false };
            return undefined;
        }
    };
    const proxy = new Proxy(reactiveProps, handler);
    return proxy as any;
}
//@endaccessor
//@split
function splitComponentProps(initialProps: Record<string, any>): {
    children: any; slotsFromProps: Record<string, any> | undefined; propsWithModels: Record<string, any>; forwardedRef: any;
} {
    const { children, slots: slotsFromProps, $models: modelsData, key: _key, ref: forwardedRef, ...propsData } = initialProps;
    const propsWithModels: Record<string, any> = { ...propsData };
    if (modelsData) {
        for (const modelKey of Object.keys(modelsData)) {
            if (modelKey === '__proto__' || modelKey === 'constructor' || modelKey === 'prototype') continue;
            const modelValue = modelsData[modelKey];
            if (isModel(modelValue)) propsWithModels[modelKey] = modelValue;
        }
    }
    return { children, slotsFromProps, propsWithModels, forwardedRef };
}
//@endsplit
function namedSlotFor(child: any): string | null {
    if (!(child && typeof child === 'object' && child.props && child.props.slot)) return null;
    if (typeof child.type === 'function') return null;
    return String(child.props.slot);
}
interface SetupContext {
    el: any; signal: any; props: any; slots: Record<string, any>; emit: () => void; parent: SetupContext | null;
    onMounted: () => void; onUnmounted: () => void; onCreated: () => void; onUpdated: () => void; expose: () => void;
    renderFn: any; update: () => void; ssr: any; _ssrLoads: Promise<void>[]; __ssrCtx: SSRContext; __ssrId: number;
    _useAsync: any; _useStream: any; $sigxB: string | undefined;
}
type ViewFn = () => any;
type SetupFn = (ctx: SetupContext) => ViewFn;
interface Factory { (props: any): any; __setup: SetupFn; __name: string | undefined; __props: any; __events: any; __ref: any; __slots: any }
function component(setup: SetupFn): Factory {
    const factory = function (props: any) {
        return { type: factory, props: props || {}, key: normalizeKey(props?.key), children: [], dom: null, [VNODE]: true };
    } as unknown as Factory;
    factory.__setup = setup; factory.__name = undefined; factory.__props = null as any; factory.__events = null as any; factory.__ref = null as any; factory.__slots = null as any;
    return factory;
}
let currentComponentContext: SetupContext | null = null;
function setCurrentInstance(ctx: SetupContext | null): SetupContext | null { const prev = currentComponentContext; currentComponentContext = ctx; return prev; }

// ---- context.ts
interface SSRContext { nextId(): number; pushComponent(id: number): void; popComponent(): number | undefined; _plugins: any[] | undefined; _streaming: boolean }
function createSSRContext(): SSRContext {
    let componentId = 0;
    const componentStack: number[] = [];
    return {
        nextId() { return ++componentId; },
        pushComponent(id: number) { componentStack.push(id); },
        popComponent() { return componentStack.pop(); },
        _plugins: undefined,
        _streaming: false
    };
}

// ---- render-core.ts
const NOOP = () => { };
const VOID_ELEMENTS = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']);
const serverUseAsync = function (this: any): any { return null; };
const serverUseStream = function (this: any): any { return null; };
interface ComponentRenderState { componentName: string; id: number; ssrLoads: Promise<void>[]; componentCtx: SetupContext; ownPropsKept: boolean }
//@state
function createComponentState(vnode: VNode, ctx: SSRContext, parentCtx: SetupContext | null, id: number): ComponentRenderState {
    const componentName = (vnode.type as any).__name || 'Anonymous';
    const allProps = vnode.props || {};
    const { children, slotsFromProps, propsWithModels: propsData } = splitComponentProps(allProps);
    const defaultChildren: any[] = [];
    let elementNamed: Record<string, any[]> | null = null;
    let defaultHasFn = false;
    if (children != null && typeof children !== 'boolean') {
        const items = Array.isArray(children) ? children : [children];
        for (const child of items) {
            const name = namedSlotFor(child);
            if (name) {
                const named: Record<string, any[]> = elementNamed ?? Object.create(null);
                elementNamed = named;
                (named[name] ?? (named[name] = [])).push(child);
            } else if (child != null && child !== false && child !== true) {
                if (typeof child === 'function') defaultHasFn = true;
                defaultChildren.push(child);
            }
        }
    }
    const slots: Record<string, any> = Object.create(null);
    if (defaultChildren.length > 0) {
        slots.default = defaultHasFn ? (scopedProps?: any) => defaultChildren.map((c) => typeof c === 'function' ? c(scopedProps) : c) : () => defaultChildren.slice();
    }
    if (elementNamed !== null) {
        for (const name in elementNamed) {
            if (name === 'default') continue;
            const list = elementNamed[name];
            slots[name] = () => list.slice();
        }
    }
    if (slotsFromProps) {
        for (const name of Object.keys(slotsFromProps)) {
            const fill = slotsFromProps[name];
            if (typeof fill === 'function') slots[name] = (scopedProps?: any) => fill(scopedProps);
        }
    }
    const ssrLoads: Promise<void>[] = [];
    const ssrHelper = { isServer: true, isHydrating: false, _ctx: ctx };
    const componentCtxInit = {
        el: null as any, signal: NOOP, props: createPropsAccessor(propsData), slots: slots, emit: NOOP, parent: parentCtx,
        onMounted: NOOP, onUnmounted: NOOP, onCreated: NOOP, onUpdated: NOOP, expose: NOOP, renderFn: null, update: NOOP,
        ssr: ssrHelper, _ssrLoads: ssrLoads, __ssrCtx: ctx, __ssrId: id, _useAsync: serverUseAsync, _useStream: serverUseStream,
        $sigxB: undefined as string | undefined
    };
    const componentCtx: SetupContext = componentCtxInit as unknown as SetupContext;
    const builtProps = (componentCtx as any).props;
    const builtSlots = (componentCtx as any).slots;
    const ownPropsKept = (componentCtx as any).props === builtProps && (componentCtx as any).slots === builtSlots;
    return { componentName, id, ssrLoads, componentCtx, ownPropsKept };
}
//@endstate
//@opentag
function serializeOpenTagProps(vnode: VNode): string {
    let props = '';
    if (vnode.props) {
        for (const key in vnode.props) {
            if (key.charCodeAt(0) === 117 && key.startsWith('use:')) throw new Error("directive");
        }
    }
    const allProps = vnode.props;
    for (const key in allProps) {
        if (key === 'children') continue;
        props += renderAttr(key, allProps[key]);
    }
    return props;
}
//@endopentag
const FLUSH = Symbol('flush');
type Suspend = { p: Promise<unknown> } | typeof FLUSH;
interface RenderBufState { len: number; threshold: number; inDefer?: boolean; lastWasText: boolean }
function emitTemplateString(s: string, buf: string[], state: RenderBufState): void {
    if (s.length === 0) return;
    if (state.lastWasText && s.charCodeAt(0) !== 60) { buf.push('<!--t-->'); state.len += 8; }
    buf.push(s);
    state.len += s.length;
    state.lastWasText = s.charCodeAt(s.length - 1) !== 62;
}
function emitText(t: string, buf: string[], state: RenderBufState): void {
    if (state.lastWasText) { buf.push('<!--t-->'); state.len += 8; }
    const s = escapeHtml(t);
    buf.push(s);
    state.len += s.length;
    state.lastWasText = true;
}
function syncSubtreeWorker(element: JSXElement, buf: string[], state: RenderBufState): boolean {
    if (element == null || element === false || element === true) return true;
    if ((element as VNode).type === Comment) { buf.push('<!---->'); state.len += 7; state.lastWasText = false; return true; }
    if (typeof element === 'string' || typeof element === 'number') { emitText(typeof element === 'string' ? element : String(element), buf, state); return true; }
    const vnode = element as VNode;
    if (vnode.type === Text) { emitText(typeof vnode.text === 'string' ? vnode.text : String(vnode.text), buf, state); return true; }
    if (vnode.type === Fragment) {
        for (const child of vnode.children) { if (!syncSubtreeWorker(child, buf, state)) return false; }
        return true;
    }
    if (typeof vnode.type === 'string') {
        const tagName = vnode.type;
        const props = serializeOpenTagProps(vnode);
        state.lastWasText = false;
        if (VOID_ELEMENTS.has(tagName)) {
            const tag = `<${tagName}${props}>`;
            buf.push(tag);
            state.len += tag.length;
            return true;
        }
        const openTag = `<${tagName}${props}>`;
        buf.push(openTag);
        state.len += openTag.length;
        for (const child of vnode.children) { if (!syncSubtreeWorker(child, buf, state)) return false; }
        const closeTag = `</${tagName}>`;
        buf.push(closeTag);
        state.len += closeTag.length;
        state.lastWasText = false;
        return true;
    }
    if (vnode.type === Template) {
        const strings = vnode.strings!;
        const slots = vnode.children;
        for (let i = 0; i < slots.length; i++) {
            emitTemplateString(strings[i], buf, state);
            if (!syncSubtreeWorker(slots[i], buf, state)) return false;
        }
        emitTemplateString(strings[slots.length], buf, state);
        return true;
    }
    return false;
}
function accepted(value: any): any {
    if (typeof value !== 'object' || value === null || isVNode(value)) return value;
    if (Array.isArray(value)) return value.map(accepted);
    if (isComputed(value)) return value;
    return null;
}
function renderSyncSubtree(element: JSXElement, buf: string[], state: RenderBufState): boolean {
    const mark = buf.length;
    const lenMark = state.len;
    const textMark = state.lastWasText;
    if (syncSubtreeWorker(element, buf, state)) return true;
    buf.length = mark;
    state.len = lenMark;
    state.lastWasText = textMark;
    return false;
}
function* renderNode(element: JSXElement, ctx: SSRContext, parentCtx: SetupContext | null, buf: string[], state: RenderBufState): Generator<Suspend, void, unknown> {
    if (element == null || element === false || element === true) return;
    if ((element as VNode).type === Comment) { buf.push('<!---->'); state.len += 7; state.lastWasText = false; return; }
    if (typeof element === 'string' || typeof element === 'number') { emitText(typeof element === 'string' ? element : String(element), buf, state); return; }
    const vnode = element as VNode;
    if (vnode.type === Text) { emitText(typeof vnode.text === 'string' ? vnode.text : String(vnode.text), buf, state); return; }
    if (vnode.type === Fragment) {
        for (const child of vnode.children) {
            if (!renderSyncSubtree(child, buf, state)) yield* renderNode(child, ctx, parentCtx, buf, state);
            else if (state.len >= state.threshold) yield FLUSH;
        }
        return;
    }
    if (vnode.type === Template) {
        const strings = vnode.strings!;
        const slots = vnode.children;
        for (let i = 0; i < slots.length; i++) {
            emitTemplateString(strings[i], buf, state);
            const slot = slots[i];
            if (!renderSyncSubtree(slot, buf, state)) yield* renderNode(slot, ctx, parentCtx, buf, state);
            else if (state.len >= state.threshold) yield FLUSH;
        }
        emitTemplateString(strings[slots.length], buf, state);
        if (state.len >= state.threshold) yield FLUSH;
        return;
    }
    if (isComponent(vnode.type)) {
        const factory = vnode.type as any;
        if (factory.__lazy && !factory.isLoaded()) throw new Error("lazy");
        if (factory.__defer && ctx._streaming) throw new Error("defer");
        const id = ctx.nextId();
        ctx.pushComponent(id);
        if (ctx._plugins) throw new Error("plugins");
        const setup = (vnode.type as any).__setup as SetupFn;
        const { componentName, ssrLoads, componentCtx } = createComponentState(vnode, ctx, parentCtx, id);
        const bufMark = buf.length;
        const prev = setCurrentInstance(componentCtx);
        try {
            const renderFn: any = setup(componentCtx);
            if (renderFn && typeof renderFn !== 'function' && typeof (renderFn as any).then === 'function') yield { p: renderFn as Promise<any> };
            if (ssrLoads.length > 0) yield { p: Promise.all(ssrLoads) };
            if (renderFn) {
                const result = accepted((renderFn as () => any)());
                if (result) {
                    if (Array.isArray(result)) {
                        for (const item of result) {
                            if (!renderSyncSubtree(item, buf, state)) yield* renderNode(item, ctx, componentCtx, buf, state);
                        }
                    } else if (!renderSyncSubtree(result, buf, state)) {
                        yield* renderNode(result, ctx, componentCtx, buf, state);
                    }
                }
            }
        } catch (e) {
            buf.length = bufMark;
            console.error(componentName, e);
        } finally {
            setCurrentInstance(prev);
        }
        const marker = `<!--$c:${id}-->`;
        buf.push(marker);
        state.len += marker.length;
        state.lastWasText = false;
        ctx.popComponent();
        if (state.len >= state.threshold) yield FLUSH;
        return;
    }
    if (typeof vnode.type === 'string') {
        const tagName = vnode.type;
        const props = serializeOpenTagProps(vnode);
        state.lastWasText = false;
        const openTag = `<${tagName}${props}>`;
        buf.push(openTag);
        state.len += openTag.length;
        for (const child of vnode.children) {
            if (!renderSyncSubtree(child, buf, state)) yield* renderNode(child, ctx, parentCtx, buf, state);
            else if (state.len >= state.threshold) yield FLUSH;
        }
        const closeTag = `</${tagName}>`;
        buf.push(closeTag);
        state.len += closeTag.length;
        state.lastWasText = false;
    }
}
async function renderToString(input: any): Promise<string> {
    const ctx = createSSRContext();
    const element = accepted(input);
    const buf: string[] = [];
    const state: RenderBufState = { len: 0, threshold: Infinity, inDefer: undefined, lastWasText: false };
    const gen = renderNode(element, ctx, null, buf, state);
    let result = gen.next();
    while (!result.done) {
        const suspend = result.value;
        if (suspend === FLUSH) { result = gen.next(); continue; }
        await (suspend as any).p;
        result = gen.next();
    }
    return buf.join('');
}

// ---- benchmarks/src/scenarios/build.ts
const Card = component((ctx) => {
    const { title } = ctx.props;
    const { slots } = ctx;
    return () => jsx('section', { class: 'card', children: [jsx('h2', { children: title }), jsx('div', { class: 'card-body', children: slots.default?.() })] });
});
const Row = component((ctx) => {
    const row = ctx.props.row as TableRow;
    return () => jsx('tr', {
        class: row.active ? 'row active' : 'row',
        children: [
            jsx('td', { children: String(row.id) }),
            jsx('td', { children: row.name }),
            jsx('td', { children: row.email }),
            jsx('td', { children: row.role }),
            jsx('td', { children: jsx('span', { style: { color: scoreColor(row.score) }, children: row.score.toFixed(2) }) }),
            jsx('td', { children: row.active ? 'yes' : 'no' })
        ]
    });
});
const Table = component((ctx) => {
    const rows = ctx.props.rows as TableRow[];
    return () => jsx('table', { class: 'data', children: jsx('tbody', { children: rows.map((row) => jsx(Row, { row }, String(row.id))) }) });
});
const Level: Factory = component((ctx) => {
    const { depth, branching } = ctx.props;
    return (): JSXElement => jsx('div', {
        class: `lvl lvl-${depth}`,
        children: depth <= 1 ? 'leaf' : Array.from({ length: branching }, (_, i): JSXElement => jsx(Level, { depth: depth - 1, branching }, String(i)))
    });
});
function smallPage(): JSXElement {
    return jsx('div', {
        id: 'app',
        children: [
            jsx('header', { children: [jsx('h1', { children: SMALL_PAGE.title }), jsx('nav', { children: SMALL_PAGE.navLinks.map((l) => jsx('a', { href: l.href, children: l.label }, l.href)) })] }),
            jsx('main', { children: SMALL_PAGE.cards.map((c, i) => jsx(Card, { title: c.title, children: c.paragraphs.map((p, j) => jsx('p', { children: p }, String(j))) }, String(i))) }),
            jsx('footer', { children: jsx('p', { children: SMALL_PAGE.footer }) })
        ]
    });
}
function build(scenario: string): JSXElement {
    if (scenario === 'small-page') return smallPage();
    if (scenario === 'large-table-1k') return jsx(Table, { rows: ROWS_1K });
    return jsx(Level, { depth: DEEP_TREE.depth, branching: DEEP_TREE.branching });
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
