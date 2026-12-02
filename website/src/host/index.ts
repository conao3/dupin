import { readFile } from 'node:fs/promises';
import path from 'node:path';
import type {
	OxContentCustomHostModule,
	OxContentCustomHostRoute,
} from '@ox-content/vite-plugin/custom-host';
import { render } from 'svelte/server';
import NotFound from '../pages/NotFound.svelte';
import { downloadMarkdown, homeMarkdown, sponsorsMarkdown } from '../markdown.ts';
import { docRoute, docTitle } from '../docs/pages.ts';
import { siteDescription, siteName, tagline } from '../site.ts';
import { docsRoutes, llmsDocs } from './docs.ts';
import { renderDocument, renderPage, type PageContext } from './document.ts';
import { cardRoute, ogImage, type OgCard } from './og.ts';

const homeCard = { title: siteName, subtitle: tagline, wordmark: true } satisfies OgCard;
const downloadCard = { title: `Download ${siteName}`, subtitle: 'For Apple silicon Macs' };
const sponsorsCard = {
	title: `${siteName} sponsors`,
	subtitle: 'Who keeps Dupin free and open source',
};

async function notFound(context: PageContext) {
	const { source: _, ...page } = renderDocument(
		context,
		{
			name: 'not-found',
			title: `Page not found · ${siteName}`,
			description: siteDescription,
			pathname: '/404.html',
			markdown: '# Page not found\n',
			image: await ogImage('/', homeCard),
		},
		render(NotFound),
		'',
	);
	return page;
}

const staticRoutes: OxContentCustomHostRoute[] = [
	{
		path: '/',
		async render(context) {
			return {
				...renderPage(
					context,
					{
						name: 'home',
						title: `${siteName}: ${tagline}`,
						description: siteDescription,
						pathname: '/',
						markdown: homeMarkdown,
						image: await ogImage('/', homeCard),
					},
					{},
				),
				lastUpdatedPaths: ['src/pages/Home.svelte', 'src/sponsors.ts', 'src/site.ts'],
			};
		},
	},
	{
		path: '/download',
		async render(context) {
			return {
				...renderPage(
					context,
					{
						name: 'download',
						title: `Download ${siteName}`,
						description:
							'Download Dupin for Apple silicon Macs: the app, Homebrew casks, or a Nix build.',
						pathname: '/download/',
						markdown: downloadMarkdown,
						image: await ogImage('/download/', downloadCard),
					},
					{},
				),
				lastUpdatedPaths: ['src/pages/Download.svelte', 'src/site.ts', '../VERSION'],
			};
		},
	},
	{
		path: '/sponsors',
		async render(context) {
			return {
				...renderPage(
					context,
					{
						name: 'sponsors',
						title: `${siteName} sponsors`,
						description: 'The companies and people who sponsor Dupin, and how to become one.',
						pathname: '/sponsors/',
						markdown: sponsorsMarkdown,
						image: await ogImage('/sponsors/', sponsorsCard),
					},
					{},
				),
				lastUpdatedPaths: ['src/pages/Sponsors.svelte', 'src/sponsors.ts', 'src/site.ts'],
			};
		},
	},
	cardRoute('/', homeCard),
	cardRoute('/download/', downloadCard),
	cardRoute('/sponsors/', sponsorsCard),
	{
		path: '/favicon.svg',
		async render(context) {
			return {
				body: await readFile(path.join(context.root, '../assets/logo/dupin.svg')),
				contentType: 'image/svg+xml',
			};
		},
	},
	{
		path: '/404.html',
		render: async (context) => ({ ...(await notFound(context)), status: 404 }),
	},
];

const host = {
	async routes(context) {
		const docs = await docsRoutes(context.root);
		const titles = new Map(
			docs
				.filter((route) => route.source)
				.map((route) => [route.path, docTitle(route.source ?? '')]),
		);
		return [
			...staticRoutes,
			{
				path: '/llms.txt',
				render() {
					return {
						body: homeMarkdown + llmsDocs((page) => titles.get(docRoute(page)) ?? page),
						contentType: 'text/plain; charset=utf-8',
					};
				},
			},
			...docs,
		];
	},
	notFound: async (context) => ({ ...(await notFound(context)), status: 404 }),
} satisfies OxContentCustomHostModule;

export default host;
