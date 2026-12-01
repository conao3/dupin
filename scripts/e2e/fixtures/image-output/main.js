import { clipboard, storage } from 'dupin';

const svg =
	'<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><rect width="128" height="128" rx="24" fill="#147d64"/><path d="M32 66l22 22 44-48" fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round" stroke-width="12"/></svg>';
const image = Uint8Array.from(svg, (character) => character.charCodeAt(0));

export async function search(query) {
	if (!query.trim()) return [];
	const record = await storage.put({ title: 'SVG preview' }, { key: 'svg', blobs: [image] });
	const handle = record.blobs[0].handle;
	return [
		{
			id: 'svg-preview',
			title: 'SVG preview',
			subtitle: 'Vector image stored by this extension',
			image: handle,
			detail: { image: handle, markdown: 'SVG image rendered in the row and detail.' },
			actions: [
				{ title: 'Copy SVG to clipboard', run: 'copySvg', data: handle },
				{ title: 'Close E2E panel', run: 'closePanel' },
			],
		},
	];
}

export const actions = {
	copySvg: async (handle) => {
		await clipboard.write({ type: 'image', blob: handle });
		return { type: 'toast', text: 'Copied SVG to clipboard' };
	},
	closePanel: async () => ({ type: 'hide' }),
};
