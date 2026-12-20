#!/usr/bin/env python3
"""hook.py <kit dir>: the fast-path hook of the #379 option-B prototype in sigx's server renderer.

A component whose factory carries `__ssr` (a writer) renders through it when the request has no
plugins: right after its id is allocated, the writer writes the component's HTML into the walk's
buffer from the vnode's props and returns true; then the walk writes the component marker as for
any component. A writer may return false (a shape it does not handle): the component then takes
sigx's own path, with the id it already has. `renderFallback` lets a writer render a vnode
(a child it cannot write itself) through sigx's walk, synchronously, into the same buffer."""
import sys
from pathlib import Path

kit = Path(sys.argv[1])
if "FastWriter" in (kit / "packages/server-renderer/src/server/render-core.ts").read_text():
    print("already hooked"); sys.exit(0)
rc = kit / "packages/server-renderer/src/server/render-core.ts"
t = rc.read_text()


def sub(old, new):
    global t
    if t.count(old) != 1:
        sys.exit(f"expected one match of {old[:60]!r}, found {t.count(old)}")
    t = t.replace(old, new)


sub("interface RenderBufState {", "export interface RenderBufState {")
sub(
    """        const id = ctx.nextId();
        ctx.pushComponent(id);
""",
    """        const id = ctx.nextId();
        ctx.pushComponent(id);

        // Fast path (#379 option B prototype): a component with a writer and a request
        // without plugins writes its HTML directly; the writer may decline (false).
        const fast = (vnode.type as any).__ssr;
        if (fast && !ctx._plugins && !(vnode.props as any).__noFast) {
            const w: FastWriter = { ctx, parentCtx, appContext, buf, state };
            if ((fast as (p: Record<string, any>, w: FastWriter) => boolean)(vnode.props, w)) {
                const fastMarker = `<!--$c:${id}-->`;
                buf.push(fastMarker);
                state.len += fastMarker.length;
                state.lastWasText = false;
                ctx.popComponent();
                if (state.len >= state.threshold) yield FLUSH;
                return;
            }
        }
""",
)
sub(
    "/** Rollback wrapper: on bail-out, restores buf/state to the entry marks. */",
    """/** Where a fast-path writer writes: the walk's buffer and state, and what a fallback needs. */
export interface FastWriter {
    ctx: SSRContext;
    parentCtx: ComponentSetupContext | null;
    appContext: AppContext | null;
    buf: string[];
    state: RenderBufState;
}

/**
 * Render `element` through sigx's own walk into a writer's buffer, synchronously: a child the
 * writer cannot write itself. Throws if the subtree suspends (async setup, lazy, useData).
 */
export function renderFallback(element: JSXElement, w: FastWriter): void {
    const g = renderNode(element, w.ctx, w.parentCtx, w.appContext, w.buf, w.state);
    let r = g.next();
    while (!r.done) {
        if (r.value !== FLUSH) throw new Error('a fast-path parent of a suspending child');
        r = g.next();
    }
}

/** Rollback wrapper: on bail-out, restores buf/state to the entry marks. */""",
)
rc.write_text(t)

bj = kit / "benchmarks/src/scenarios/build-jsx.tsx"
b = bj.read_text()
if "export { Card, Row, Table, Level };" not in b:
    b += "\n// The prototype's writers (experiments/velt-real/fast.ts) attach to these.\nexport { Card, Row, Table, Level };\n"
bj.write_text(b)
print("hooked")
