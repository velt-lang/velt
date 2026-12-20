#!/usr/bin/env python3
"""hook3.py <kit dir>: the fast-path hook declines only when a plugin of the request has a
component hook (transformComponentContext, resolveBoundary, afterRenderComponent): sigx installs
plugins on every request (state serialization), which have none. The writer slot is read through
`any` (a read through the factory's type trips #1411 on its `void` `__ref` brand)."""
import sys
from pathlib import Path
p = Path(sys.argv[1]) / "packages/server-renderer/src/server/render-core.ts"
t = p.read_text()
typed = "        const fast = (vnode.type as unknown as ComponentFactory<any, any, any>).__ssr;\n"
anyr = "        const fast = (vnode.type as any).__ssr;\n"
t = t.replace(typed, anyr)
t = t.replace(", AppContext, ComponentFactory } from 'sigx';", ", AppContext } from 'sigx';")
old_cond = "        if (fast && !ctx._plugins && !(vnode.props as any).__noFast) {\n"
new_cond = "        if (fast && !componentHooksIn(ctx) && !(vnode.props as any).__noFast) {\n"
if new_cond not in t:
    if t.count(old_cond) != 1:
        sys.exit("hook3: no condition")
    t = t.replace(old_cond, new_cond)
    anchor = "/** Where a fast-path writer writes: the walk's buffer and state, and what a fallback needs. */"
    t = t.replace(anchor, """/** Whether a plugin of the request hooks into components (the fast path then declines). */
function componentHooksIn(ctx: SSRContext): boolean {
    if (!ctx._plugins) return false;
    for (const plugin of ctx._plugins) {
        const s = plugin.server;
        if (s && (s.transformComponentContext || s.resolveBoundary || s.afterRenderComponent)) return true;
    }
    return false;
}

""" + anchor)
p.write_text(t)
print("hook3")
