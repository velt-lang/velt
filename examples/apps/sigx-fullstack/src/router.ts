import { signal, defineInjectable, type Signal } from 'sigx';

/** A page of the app, parsed from a URL path. */
export type Route =
    | { page: 'list' }
    | { page: 'book'; id: number }
    | { page: 'new' }
    | { page: 'missing' };

export function parseUrl(url: string): Route {
    const path = url.split('?')[0].split('#')[0];
    if (path === '/' || path === '/books') return { page: 'list' };
    if (path === '/books/new') return { page: 'new' };
    const m = /^\/books\/(\d+)$/.exec(path);
    if (m !== null) return { page: 'book', id: Number(m[1]) };
    return { page: 'missing' };
}

export function routeUrl(route: Route): string {
    if (route.page === 'book') return `/books/${route.id}`;
    if (route.page === 'new') return '/books/new';
    return '/books';
}

export interface Router {
    readonly current: Signal<{ route: Route }>;
    navigate(url: string): void;
}

/** One router per app instance: per request on the server, one for the page in the browser. */
export function createRouter(url: string): Router {
    const current = signal({ route: parseUrl(url) });
    const navigate = (to: string): void => {
        if (typeof window !== 'undefined') window.history.pushState({}, '', to);
        current.route = parseUrl(to);
    };
    if (typeof window !== 'undefined') {
        window.addEventListener('popstate', () => {
            current.route = parseUrl(window.location.pathname);
        });
    }
    return { current, navigate };
}

export const useRouter = defineInjectable<Router>('Router');
