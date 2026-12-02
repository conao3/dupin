import { readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import type { OxContentCustomHostRoute } from '@ox-content/vite-plugin/custom-host';
import { render } from 'svelte/server';
import Docs from '../pages/Docs.svelte';
import { docComponents } from '../docs/components.ts';
import { keepSidebarScroll } from '../docs/sidebar-scroll.ts';
import { imageRoute, imageTypes, linkedImages } from '../docs/links.ts';
import {
	docPaths,
	docRoute,
	docTitle,
	githubUrl,
	markdownRoute,
	sections,
	type DocPath,
} from '../docs/pages.ts';
import { siteName, siteUrl } from '../site.ts';
import { inlineScript, json, renderDocument } from './document.ts';
import { cardRoute, ogImage, type OgCard } from './og.ts';

const docCard = (page: DocPath, title: string): OgCard => ({
	title,
	subtitle: sections.find((section) => (section.pages as readonly string[]).includes(page))?.title,
});

const docsDir = (root: string) => path.join(root, '../docs');

function docDescription(source: string): string {
	const paragraph = source
		.replace(/^# .+$/m, '')
		.split(/\n\s*\n/)
		.map((block) => block.trim())
		.find((block) => block && !/^[#<|`>-]/.test(block));
	return (paragraph ?? '')
		.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/[`*_]/g, '')
		.replace(/\s+/g, ' ')
		.slice(0, 200);
}

const docsNav = (titles: ReadonlyMap<DocPath, string>) =>
	sections.map((section) => ({
		title: section.title,
		intro: 'intro' in section ? section.intro : undefined,
		pages: section.pages.map((page) => ({ title: titles.get(page) ?? page, href: docRoute(page) })),
	}));

const searchPages = Object.fromEntries(
	docPaths.map((page) => [page.replace(/\.md$/, ''), docRoute(page)]),
);

export async function docsRoutes(root: string): Promise<OxContentCustomHostRoute[]> {
	const sources = new Map(
		await Promise.all(
			docPaths.map(
				async (page) => [page, await readFile(path.join(docsDir(root), page), 'utf8')] as const,
			),
		),
	);
	const titles = new Map(docPaths.map((page) => [page, docTitle(sources.get(page) ?? '')]));
	const nav = docsNav(titles);
	const pagesRoutes = docPaths.map((page): OxContentCustomHostRoute => {
		const source = sources.get(page) ?? '';
		const inputPath = path.join('../docs', page);
		return {
			path: docRoute(page),
			inputPath,
			source,
			async render(context) {
				const rendered = await context.markdown.render({ source, documentPath: inputPath });
				const html = docComponents(rendered.html);
				const title = titles.get(page) ?? siteName;
				return {
					...renderDocument(
						context,
						{
							name: 'docs',
							title: `${title} · ${siteName} docs`,
							description: docDescription(source),
							pathname: docRoute(page),
							markdown: source,
							image: await ogImage(docRoute(page), docCard(page, title)),
							markdownPath: markdownRoute(page),
						},
						render(Docs, {
							props: {
								title,
								html,
								current: docRoute(page),
								sourceUrl: githubUrl(`docs/${page}`),
								sections: nav,
							},
						}),
						`<script type="application/json" id="docs-pages">${json(searchPages)}</script>\n${inlineScript(keepSidebarScroll)}`,
					),
					lastUpdatedPaths: [inputPath],
				};
			},
		};
	});
	const repoRoot = path.join(root, '..');
	const docsImages = (await readdir(path.join(docsDir(root), 'images'), { recursive: true })).map(
		(file) => `docs/images/${file.split(path.sep).join('/')}`,
	);
	const linked = docPaths.flatMap((page) =>
		linkedImages(repoRoot, path.join(docsDir(root), page), sources.get(page) ?? ''),
	);
	const imageRoutes = [...new Set([...docsImages, ...linked])].flatMap(
		(repoPath): OxContentCustomHostRoute[] => {
			const contentType = imageTypes[path.extname(repoPath).toLowerCase()];
			if (!contentType) return [];
			return [
				{
					path: imageRoute(repoPath),
					async render() {
						return { body: await readFile(path.join(repoRoot, repoPath)), contentType };
					},
				},
			];
		},
	);
	const cardRoutes = docPaths.map((page) =>
		cardRoute(docRoute(page), docCard(page, titles.get(page) ?? siteName)),
	);
	return [...pagesRoutes, ...imageRoutes, ...cardRoutes];
}

export const llmsDocs = (titles: (page: DocPath) => string) =>
	`\n## Documentation\n\n${docPaths
		.map((page) => `- [${titles(page)}](${siteUrl}${markdownRoute(page)})`)
		.join('\n')}\n`;
