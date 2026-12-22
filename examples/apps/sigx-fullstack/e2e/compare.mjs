// The same pages from the Velt and the Node server, byte for byte. Each document is saved to
// target/compare/<server>/ and a difference is printed as a unified diff.
import { execFileSync } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fetchDocument } from './checks.mjs';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '..', 'target', 'compare');
const PAGES = ['/books', '/books/2', '/books/new', '/nowhere'];

export async function diffDocuments(veltBase, nodeBase) {
    let failed = 0;
    for (const bot of [true, false]) {
        for (const path of PAGES) {
            const name = `${bot ? 'blocking' : 'stream'}${path.replaceAll('/', '_')}.html`;
            const files = {};
            for (const [server, base] of [['velt', veltBase], ['node', nodeBase]]) {
                const doc = await fetchDocument(base, path, { bot });
                files[server] = join(OUT, server, name);
                await mkdir(dirname(files[server]), { recursive: true });
                await writeFile(files[server], `status ${doc.status}\n${doc.html}`);
            }
            try {
                execFileSync('diff', ['-u', files.node, files.velt], { encoding: 'utf8' });
                console.log(`ok   same HTML ${bot ? 'blocking' : 'stream  '} ${path}`);
            } catch (e) {
                failed++;
                console.log(`FAIL HTML differs ${bot ? 'blocking' : 'stream'} ${path}\n${e.stdout}`);
            }
        }
    }
    return failed;
}
