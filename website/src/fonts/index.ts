import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import type { ThemeWebFont } from '@ox-content/vite-plugin';
import ja from './ja.json' with { type: 'json' };

const file = path.join(import.meta.dirname, 'shippori-mincho-b1-bold-ja.woff2');

const contentHash = createHash('sha256').update(readFileSync(file)).digest('hex').slice(0, 10);

export const japaneseFont = {
	family: 'Shippori Mincho B1',
	path: file,
	selfHost: true,
	weights: [700],
	subsets: [contentHash],
	display: 'swap',
	unicodeRange: ja.unicodeRange,
	preload: true,
} satisfies ThemeWebFont;
