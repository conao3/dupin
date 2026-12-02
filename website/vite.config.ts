import { cloudflare } from '@cloudflare/vite-plugin';
import { oxContentCustomHost, type OxContentOptions } from '@ox-content/vite-plugin';
import { svelte } from '@rsvelte/vite-plugin-svelte';
import { cloudflareRedirect } from '@ryoppippi/vite-plugin-cloudflare-redirect';
import path from 'node:path';
import { defineConfig } from 'vite';
import { staticAssetsDir } from './cloudflare-assets.ts';
import { docsLinks } from './src/docs/links.ts';
import { japaneseFont } from './src/fonts/index.ts';
import { repo, siteName, siteUrl } from './src/site.ts';

const repositoryRoot = path.resolve(import.meta.dirname, '..');

const oxContentOptions = {
	srcDir: '../docs',
	transformers: [docsLinks(repositoryRoot)],
	search: { limit: 40 },
	outDir: staticAssetsDir,
	docs: false,
	icons: { include: ['src/**/*.{css,ts,svelte}'] },
	siteMaps: { llms: false },
	ssg: {
		siteName,
		siteUrl,
		minifyHtml: true,
		markdownSource: { alternate: true },
		theme: { fonts: { named: { japanese: japaneseFont } } },
	},
} satisfies OxContentOptions;

export default defineConfig({
	appType: 'mpa',
	plugins: [
		cloudflare(),
		svelte({ configFile: false }),
		cloudflareRedirect({
			mode: 'generate',
			entries: [
				{ from: '/gh', to: repo, status: 302 },
				{ from: '/gh/*', to: `${repo}/:splat`, status: 302 },
			],
		}),
		...oxContentCustomHost({
			host: '/src/host/index.ts',
			oxContent: oxContentOptions,
			dev: { routeDependencies: [{ path: 'src', kind: 'directory' }] },
			build: { transformHtml: false },
		}),
	],
	build: { rollupOptions: { input: 'index.html' } },
	server: { fs: { allow: [repositoryRoot] } },
});
