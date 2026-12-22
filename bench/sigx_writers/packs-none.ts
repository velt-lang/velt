// The diff test's packs before islands and resume build on Velt: none (configurations 1 and 2 then
// render with no plugin).
import type { SSRPlugin } from '../../packages/server-renderer/src/plugin.ts';

export function packsWithClaims(): SSRPlugin[] {
    return [];
}

export function packsUndeclared(): SSRPlugin[] {
    return [];
}
