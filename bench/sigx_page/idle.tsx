import { component, useData } from '@sigx/runtime-core';
import { renderToString } from '@sigx/server-renderer/server';
const Idle = component(() => {
    const none = useData((): string | null => null, async (k) => k + '!');
    return () => <div>{none.state} {none.match({ idle: () => <p>idle</p>, error: (e) => <p>{e.message}</p>, ready: (v) => <p>{v}</p> })}</div>;
});
async function main(): Promise<void> { console.log(await renderToString(<Idle />)); }
void main();
