/**
 * Rows driver for sigx's SSR writers: main <out dir> <scenario> <renders> <walk|writers> <config>.
 * Renders the JSX scenario (build-jsx.tsx) `renders` times with the plugins of `config`
 * (difftest.tsx's: 0 none, 1 islands + resume, 2 the same without their claims, 3 a plugin with
 * component hooks that claims nothing), through sigx's walk or with the writers attached, and
 * writes the last HTML to <out>/<variant>-<config>-<scenario>.html.
 */
import { writeFileSync } from 'velt/fs';
import { createSSR } from '../../packages/server-renderer/src/ssr.ts';
import type { SSRPlugin } from '../../packages/server-renderer/src/plugin.ts';
import { packsWithClaims, packsUndeclared } from './packs.ts';
import { buildJsx, type JsxScenarioName } from '../../benchmarks/src/scenarios/build-jsx.tsx';
import { installWriters } from './writers.ts';

function claimNothing(): SSRPlugin {
    return {
        name: 'claim-nothing',
        server: {
            claims: { component: (_type: any) => false },
            resolveBoundary: () => undefined,
            transformComponentContext: () => {},
            afterRenderComponent: () => {}
        }
    };
}

function plugins(config: number): SSRPlugin[] {
    switch (config) {
        case 1: return packsWithClaims();
        case 2: return packsUndeclared();
        case 3: return [claimNothing()];
        default: return [];
    }
}

async function main(): Promise<void> {
    const args = process.argv.slice(2);
    const outDir = args[0];
    const scenario = args[1] as JsxScenarioName;
    const renders = Number(args[2]);
    const variant = args[3];
    const config = Number(args[4]);
    if (variant === 'writers') installWriters(false);
    let html = '';
    for (let i = 0; i < renders; i++) {
        html = await createSSR({ plugins: plugins(config) }).render(buildJsx(scenario));
    }
    writeFileSync(outDir + '/' + variant + '-' + config + '-' + scenario + '.html', html);
    console.log(variant + ' ' + config + ' ' + scenario + ' bytes ' + html.length);
}

main();
