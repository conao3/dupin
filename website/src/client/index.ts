import '../styles/site.css';
import '../styles/docs.css';
import { hydrate, mount } from 'svelte';
import DocsSearch from '../components/DocsSearch.svelte';
import { startAppearanceDemo } from './appearance-demo.ts';
import { startLauncherDemo } from './launcher-demo.ts';
import { pages, type PageName } from '../pages/index.ts';

const app = document.getElementById('app');
const name = app?.dataset.page;
const props = document.getElementById('page-props')?.textContent;

if (app && name && name in pages && props) {
	hydrate(pages[name as PageName], { target: app, props: JSON.parse(props) });
}

// A docs page is static HTML apart from its search box.
const search = document.getElementById('docs-search');
const searchPages = document.getElementById('docs-pages')?.textContent;
if (search && searchPages) {
	mount(DocsSearch, { target: search, props: { pages: JSON.parse(searchPages) } });
}

const launcherDemo = document.querySelector<HTMLElement>(
	'[data-launcher-demo]:not([data-deferred])',
);
if (launcherDemo) startLauncherDemo(launcherDemo);

const appearanceDemo = document.querySelector<HTMLElement>('[data-appearance-demo]');
if (appearanceDemo) startAppearanceDemo(appearanceDemo);
