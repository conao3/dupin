import { expect, test, type Page } from 'playwright/test';
import { docPaths, docRoute } from '../src/docs/pages.ts';

async function resize(page: Page, width: number) {
	await page.setViewportSize({ width, height: 900 });
	// Let media-query events and ResizeObserver settle before the next breakpoint change.
	await page.evaluate(
		() =>
			new Promise<void>((resolve) => {
				requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
			}),
	);
}

async function expectContained(page: Page) {
	const overflow = await page.evaluate(() => {
		const article = document.querySelector<HTMLElement>('.docs-content')!;
		const sidebar = document.querySelector<HTMLElement>('.docs-sidebar')!;
		return {
			page: document.documentElement.scrollWidth - document.documentElement.clientWidth,
			article: article.scrollWidth - article.clientWidth,
			sidebar: sidebar.scrollWidth - sidebar.clientWidth,
		};
	});
	expect(
		overflow.page,
		'The document must fit without hiding horizontal overflow',
	).toBeLessThanOrEqual(1);
	expect(
		overflow.sidebar,
		'The contents list must wrap long translated labels',
	).toBeLessThanOrEqual(1);
	expect(
		overflow.article,
		'Only code blocks and tables may scroll horizontally',
	).toBeLessThanOrEqual(1);
}

// Exercise the language change and nested inline wrappers used by browser translation. This
// deliberately avoids a live translation service: its output and availability are not stable.
async function translate(page: Page, lang: string) {
	await page.evaluate((language) => {
		document.documentElement.lang = language;
		const walker = document.createTreeWalker(
			document.querySelector('.docs-content')!,
			NodeFilter.SHOW_TEXT,
		);
		const nodes: Text[] = [];
		while (walker.nextNode()) {
			const node = walker.currentNode as Text;
			if (
				node.textContent?.trim() &&
				!node.parentElement?.closest('script, style, pre, code, kbd')
			) {
				nodes.push(node);
			}
		}
		for (const node of nodes) {
			const outer = document.createElement('font');
			const inner = document.createElement('font');
			outer.style.verticalAlign = inner.style.verticalAlign = 'inherit';
			node.replaceWith(outer);
			outer.append(inner);
			inner.append(node);
		}
		const paragraph = document.querySelector('.docs-content > p font font');
		if (paragraph) {
			paragraph.textContent = language.startsWith('ja')
				? 'ブラウザで日本語に翻訳した後も、文章とリンク、キーボード操作の説明を読みやすく表示します。'
				: 'Die Dokumentation bleibt auch mit längeren übersetzten Beschriftungen und Wörtern lesbar.';
		}
		for (const link of document.querySelectorAll(
			'.nav-links a, .footer-links a, .docs-toc nav a',
		)) {
			link.textContent = language.startsWith('ja')
				? 'ドキュメントと使い方'
				: 'Dokumentationsübersicht';
		}
	}, lang);
}

for (const route of [
	'/docs/',
	'/docs/philosophy/',
	'/docs/name/',
	'/docs/configuration/',
	'/docs/features/extensions/',
]) {
	test(`${route} keeps typography and layout after translation`, async ({ page }) => {
		await page.goto(route);
		const selectors = [
			'.docs-content > h1',
			'.docs-content > p',
			'.docs-content code',
			'.docs-content kbd',
			'.japanese-quote',
		];
		const typography = () =>
			page.evaluate(
				(queries) =>
					queries.map((query) => {
						const element = document.querySelector(query);
						if (!element) return null;
						const style = getComputedStyle(element);
						return [style.fontSize, style.fontFamily, style.letterSpacing];
					}),
				selectors,
			);
		const original = await typography();
		for (const lang of ['ja', 'ja-JP', 'de']) {
			await translate(page, lang);
			expect(await typography()).toEqual(original);
			const paragraph = page.locator('.docs-content > p').first();
			if (await paragraph.count()) {
				const sizes = await paragraph.evaluate((p) =>
					[p, ...p.querySelectorAll('font')].map((el) => getComputedStyle(el).fontSize),
				);
				expect(new Set(sizes).size, 'Translation wrappers must inherit the paragraph size').toBe(1);
			}
			for (const width of [320, 768, 821, 1440]) {
				await resize(page, width);
				await expectContained(page);
				if (width > 820) {
					await page.evaluate(() => window.scrollTo({ top: 1000, behavior: 'instant' }));
					await expect
						.poll(() =>
							page.evaluate(() => {
								const header = document.querySelector('.nav')!.getBoundingClientRect();
								const sidebar = document.querySelector('.docs-sidebar')!.getBoundingClientRect();
								return sidebar.top >= header.bottom;
							}),
						)
						.toBe(true);
					await page.evaluate(() => window.scrollTo({ top: 0, behavior: 'instant' }));
				}
			}
		}
	});
}

test('every published document fits its viewport', async ({ page }) => {
	test.setTimeout(120_000);
	for (const path of docPaths) {
		await page.goto(docRoute(path));
		await expect(page.locator('.docs-content h1').first()).toBeVisible();
		await expectContained(page);
	}
});

test('long inline paths wrap while code blocks and tables remain scrollable', async ({ page }) => {
	await page.setViewportSize({ width: 320, height: 800 });
	await page.goto('/docs/');
	await page.locator('.docs-content').evaluate((article) => {
		const long = 'VeryLongUnbrokenExtensionIdentifier'.repeat(12);
		const p = document.createElement('p');
		const code = document.createElement('code');
		code.textContent = long;
		p.append(code);
		const pre = document.createElement('pre');
		pre.textContent = long;
		pre.id = 'wide-code';
		const table = document.createElement('table');
		table.id = 'wide-table';
		const cell = table.insertRow().insertCell();
		cell.textContent = long;
		cell.style.whiteSpace = 'nowrap';
		article.append(p, pre, table);
	});
	await expectContained(page);
	for (const selector of ['#wide-code', '#wide-table']) {
		expect(await page.locator(selector).evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(
			true,
		);
	}
});

test('the contents list works from the keyboard across breakpoints', async ({
	page,
	browserName,
}) => {
	await resize(page, 820);
	await page.goto('/docs/');
	const toc = page.locator('.docs-toc');
	const summary = toc.locator('summary');
	await expect(toc).not.toHaveAttribute('open');
	await summary.focus();
	await page.keyboard.press('Enter');
	await expect(toc).toHaveAttribute('open');
	await page.keyboard.press('Tab');
	// Safari's default macOS setting skips links with Tab; Option-Tab reaches every item.
	if (
		browserName === 'webkit' &&
		!(await toc
			.locator('a')
			.first()
			.evaluate((el) => el === document.activeElement))
	) {
		await summary.focus();
		await page.keyboard.press('Alt+Tab');
	}
	await expect(toc.locator('a').first()).toBeFocused();
	await resize(page, 821);
	await expect(toc).toHaveAttribute('open');
	await resize(page, 820);
	await expect(toc).not.toHaveAttribute('open');
	await expect(summary).toBeFocused();
	await resize(page, 1440);
	await expect(toc).toHaveAttribute('open');
	await expect(toc.locator('[aria-current="page"]')).toBeVisible();
});

test('the contents list remains available without JavaScript', async ({ browser, baseURL }) => {
	const context = await browser.newContext({ javaScriptEnabled: false, baseURL });
	try {
		const page = await context.newPage();
		await page.goto('/docs/');
		await expect(page.locator('.docs-toc [aria-current="page"]')).toBeVisible();
		await page.setViewportSize({ width: 375, height: 812 });
		await page.locator('.docs-toc summary').focus();
		await page.keyboard.press('Enter');
		await page.setViewportSize({ width: 1440, height: 900 });
		await expect(page.locator('.docs-toc summary')).toBeVisible();
		await page.locator('.docs-toc summary').focus();
		await page.keyboard.press('Enter');
		await expect(page.locator('.docs-toc [aria-current="page"]')).toBeVisible();
	} finally {
		await context.close();
	}
});

test('the Appearance page shows the Settings screenshot without JavaScript', async ({
	browser,
	baseURL,
}) => {
	const context = await browser.newContext({ javaScriptEnabled: false, baseURL });
	try {
		const page = await context.newPage();
		await page.goto('/docs/features/appearance/');
		const demo = page.locator('[data-appearance-demo]');
		await expect(demo.locator('img')).toBeVisible();
		await expect(demo.locator('[data-caption="still"]')).toBeVisible();
		await expect(demo.locator('[data-caption="live"]')).toBeHidden();
		await expect(demo.locator('canvas')).toHaveCSS('opacity', '0');
	} finally {
		await context.close();
	}
});

test('narrower than Settings, the Appearance demo scrolls inside its stage', async ({ page }) => {
	await page.goto('/docs/features/appearance/');
	const stage = page.locator('[data-appearance-demo] .stage');
	for (const width of [320, 1440]) {
		await resize(page, width);
		await expectContained(page);
	}
	await resize(page, 320);
	expect(await stage.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
});

test('the Appearance demo animates only while it is in view', async ({ page }) => {
	// A stand-in for the built demo records what the page tells it, so this needs no GPU.
	await page.route('**/demo/appearance/app.js', (route) =>
		route.fulfill({
			contentType: 'text/javascript',
			body: `
				window.onScreen = [];
				export default async function () {}
				export function enter() {}
				export function set_on_screen(onScreen) { window.onScreen.push(onScreen); }
			`,
		}),
	);
	await page.goto('/docs/features/appearance/');
	const last = () =>
		page.evaluate(() => (window as unknown as { onScreen?: boolean[] }).onScreen?.at(-1));
	const demo = page.locator('[data-appearance-demo]');
	await demo.scrollIntoViewIfNeeded();
	await expect.poll(last).toBe(true);
	await page.evaluate(() => window.scrollTo({ top: 0, behavior: 'instant' }));
	await demo.evaluate((el) => {
		const spacer = document.createElement('div');
		spacer.style.height = '300vh';
		el.before(spacer);
	});
	await expect.poll(last).toBe(false);
	await demo.scrollIntoViewIfNeeded();
	await expect.poll(last).toBe(true);
});

test('print uses the page width and wraps code and tables', async ({ page }) => {
	await page.goto('/docs/features/extensions/');
	await page.emulateMedia({ media: 'print' });
	await expect(page.locator('.docs-sidebar')).toBeHidden();
	await expect(page.locator('.nav')).toBeHidden();
	await expect(page.locator('footer.footer')).toBeHidden();
	await expect(page.locator('.doc-pipeline .footer')).toBeVisible();
	await expect(page.locator('body')).toHaveCSS('background-color', 'rgb(255, 255, 255)');
	await expect(page.locator('.docs-main')).toHaveCSS('max-width', 'none');
	await expect(page.locator('.docs-content pre').first()).toHaveCSS('white-space', 'pre-wrap');
	await expect(page.locator('.docs-content table').first()).toHaveCSS('display', 'table');
	await expectContained(page);
});

test('light, dark, reduced motion and forced colors preserve readable layout', async ({ page }) => {
	await page.goto('/docs/philosophy/');
	for (const colorScheme of ['light', 'dark'] as const) {
		await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
		await expect(page.locator('html')).toHaveCSS('scroll-behavior', 'auto');
		await expectContained(page);
	}
	await page.emulateMedia({ forcedColors: 'active' });
	await expect(page.locator('.docs-content h1')).toBeVisible();
	await expectContained(page);
});
