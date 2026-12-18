import { component, useHead } from 'sigx';
import { useRouter } from './router';
import { BookList } from './pages/BookList';
import { BookDetail } from './pages/BookDetail';
import { NewBook } from './pages/NewBook';

const NAV = [
    { href: '/books', label: 'Books' },
    { href: '/books/new', label: 'Add a book' },
];

export const App = component(() => {
    const router = useRouter();
    useHead({ titleTemplate: '%s · sigx on Velt' });
    return () => {
        const route = router.current.route;
        return (
            <>
                <header>
                    <strong>sigx on Velt</strong>
                    <nav>
                        {NAV.map(({ href, label }) => (
                            <a
                                href={href}
                                onClick={(e) => { (e as MouseEvent).preventDefault(); router.navigate(href); }}
                            >{label}</a>
                        ))}
                    </nav>
                </header>
                <main>
                    {route.page === 'list' && <BookList />}
                    {route.page === 'book' && <BookDetail id={route.id} />}
                    {route.page === 'new' && <NewBook />}
                    {route.page === 'missing' && <p class="error">Page not found.</p>}
                </main>
            </>
        );
    };
});
