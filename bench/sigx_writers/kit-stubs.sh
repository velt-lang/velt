#!/bin/bash
# Kit only (not part of the sigx change): the islands and resume packs import their client half
# (@sigx/server-renderer/client), whose lazy loaders use dynamic import(), which Velt can't compile
# (#936). A server render never calls them: replace the three dynamic imports with a rejection.
set -eu
C=~/velt-build/s704/kit/packages/server-renderer/src/client
sed -i "s|^type HydrationCore = typeof import('./hydration-core');|type HydrationCore = any; // kit stub|" $C/scheduler.ts
sed -i "s|Promise.all(\[import('./hydration-core.js'), resolveClientPlugins()\])|Promise.all([Promise.reject(new Error('client only (kit stub)')), resolveClientPlugins()])|" $C/scheduler.ts
sed -i "s|const load = import(/\* @vite-ignore \*/ url).then(|const load = Promise.reject<Record<string, any>>(new Error('client only (kit stub)')).then(|" $C/chunk-loader.ts
grep -c "kit stub" $C/scheduler.ts $C/chunk-loader.ts
