import type { OxContentCustomHostRenderContext } from '@ox-content/vite-plugin/custom-host';
import { render } from 'svelte/server';
import type { Component } from 'svelte';
import { pages, type PageName, type PageProps } from '../pages/index.ts';
import { channels, downloadChannel, repo, siteDescription, siteName, siteUrl } from '../site.ts';
import type { OgImage } from './og.ts';

export type PageContext = Pick<OxContentCustomHostRenderContext, 'mode' | 'assets'>;

function assetHead(context: PageContext, preloadJapaneseFont: boolean): string {
	const selfHostedAssets = preloadJapaneseFont
		? context.assets.selfHosted
		: { ...context.assets.selfHosted, preloads: [] };
	return context.mode === 'serve'
		? context.assets.document({
				sharedStyles: ['/src/styles/site.css', '/src/styles/docs.css'],
				clientEntries: ['/src/client/index.ts'],
				selfHostedAssets,
			}).headHtml
		: context.assets.document({
				clientEntries: ['index.html'],
				crossorigin: true,
				selfHostedAssets,
			}).headHtml;
}

const escapeHtml = (value: string) =>
	value.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;');

export const json = (value: unknown) => JSON.stringify(value).replaceAll('<', '\\u003c');

export const inlineScript = (run: () => void) => `<script>(${run.toString()})()</script>`;

type Page = {
	name: string;
	title: string;
	description: string;
	pathname: string;
	markdown: string;
	markdownPath?: string;
	image: OgImage;
};

export function renderPage<Name extends PageName>(
	context: OxContentCustomHostRenderContext,
	page: Page & { name: Name },
	props: PageProps[Name],
) {
	const component = pages[page.name] as Component<PageProps[Name]>;
	return renderDocument(
		context,
		page,
		render(component, { props }),
		`<script type="application/json" id="page-props">${json(props)}</script>`,
	);
}

export function renderDocument(
	context: PageContext,
	page: Page,
	rendered: { head: string; body: string },
	data: string,
) {
	const url = new URL(page.pathname, siteUrl).href;
	const homeUrl = new URL('/', siteUrl).href;
	const image = page.image.url;
	const imageAlt = escapeHtml(page.title);
	const structuredData = {
		'@context': 'https://schema.org',
		'@graph': [
			{ '@type': 'WebSite', '@id': `${siteUrl}/#website`, url: homeUrl, name: siteName },
			{
				'@type': 'SoftwareApplication',
				'@id': `${siteUrl}/#app`,
				name: siteName,
				url: homeUrl,
				description: siteDescription,
				image,
				operatingSystem: 'macOS 14 or later (Apple silicon)',
				applicationCategory: 'UtilitiesApplication',
				downloadUrl: channels[downloadChannel].dmg,
				license: `${repo}/blob/main/LICENSE`,
			},
			{
				'@type': 'WebPage',
				'@id': `${url}#page`,
				url,
				name: page.title,
				description: page.description,
				isPartOf: { '@id': `${siteUrl}/#website` },
				about: { '@id': `${siteUrl}/#app` },
			},
		],
	};
	const html = `<!doctype html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(page.title)}</title>
<meta name="description" content="${escapeHtml(page.description)}">
<meta name="theme-color" content="#000000">
<meta property="og:type" content="website">
<meta property="og:title" content="${escapeHtml(page.title)}">
<meta property="og:description" content="${escapeHtml(page.description)}">
<meta property="og:site_name" content="${siteName}">
<meta property="og:url" content="${url}">
<meta property="og:image" content="${image}">
<meta property="og:image:type" content="image/png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="${imageAlt}">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="${escapeHtml(page.title)}">
<meta name="twitter:description" content="${escapeHtml(page.description)}">
<meta name="twitter:image" content="${image}">
<meta name="twitter:image:alt" content="${imageAlt}">
<link rel="canonical" href="${url}">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="alternate" type="text/markdown" href="${page.markdownPath ?? (page.pathname === '/' ? '/index.md' : `${page.pathname.replace(/\/$/, '')}.md`)}">
<link rel="alternate" type="text/plain" href="/llms.txt" title="llms.txt">
<script type="application/ld+json">${json(structuredData)}</script>
${assetHead(context, page.markdown.includes('lang="ja"'))}
${rendered.head}
</head>
<body>
<div id="app" data-page="${page.name}">${rendered.body}</div>
${data}
</body>
</html>`;
	return { html, title: page.title, description: page.description, source: page.markdown };
}
