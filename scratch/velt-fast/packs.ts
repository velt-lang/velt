// The diff test's packs: islands and resume (their Velt entries: server half only), with their
// claims, and with the claims removed (their component hooks then run around writers).
import type { SSRPlugin } from '../../packages/server-renderer/src/plugin.ts';
import { islandsPlugin } from '../../packages/ssr-islands/src/velt.ts';
import '../../packages/ssr-islands/src/client-directives.ts';
import { resumePlugin } from '../../packages/resume/src/velt.ts';

/** `pack` (a fresh one) with its claims removed. */
function undeclared(pack: SSRPlugin): SSRPlugin {
    pack.server!.claims = undefined;
    return pack;
}

export function packsWithClaims(): SSRPlugin[] {
    return [islandsPlugin(), resumePlugin()];
}

export function packsUndeclared(): SSRPlugin[] {
    return [undeclared(islandsPlugin()), undeclared(resumePlugin())];
}
