import { dictionary, DupinError } from 'dupin';
import type { DictionaryEntry, Item, SearchContext } from 'dupin';

const MAX_ID_BYTES = 128;
const MAX_TITLE_BYTES = 512;
const MAX_METADATA_BYTES = 512;
const MAX_URL_BYTES = 2048;
const MAX_UTF8_BYTES_PER_UTF16_UNIT = 3;

const QUIET = new Set(['invalid', 'needs-consent', 'disabled']);

export async function search(query: string, ctx: SearchContext): Promise<Item[]> {
	const term = query.trim();
	let entries: DictionaryEntry[];
	try {
		entries = await dictionary.lookup(term);
	} catch (error) {
		if (error instanceof DupinError && QUIET.has(error.code)) return [];
		throw error;
	}
	return entries.slice(0, ctx.limit).map((entry, index) => row(term, entry, index));
}

function row(term: string, entry: DictionaryEntry, index: number): Item {
	const id = `dictionary:${cut(term, MAX_ID_BYTES - 16)}`;
	const url = `dict://${dictLinkEncode(term)}`;
	return {
		id: index === 0 ? id : `${id}#${index}`,
		title: oneLine(entry.headword, MAX_TITLE_BYTES) || term,
		detail: {
			markdown: entry.markdown,
			metadata: entry.pronunciation
				? [{ label: 'Pronunciation', text: oneLine(entry.pronunciation, MAX_METADATA_BYTES) }]
				: [],
		},
		actions: [
			...(url.length <= MAX_URL_BYTES ? [{ title: 'Open in Dictionary', open: url }] : []),
			...(entry.text ? [{ title: 'Copy Definition', copy: entry.text }] : []),
		],
	};
}

function dictLinkEncode(term: string): string {
	return encodeURIComponent(term).replace(
		/[!'()*]/g,
		(c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`,
	);
}

function oneLine(text: string, maxBytes: number): string {
	return cut(text.replace(/\s+/g, ' ').trim(), maxBytes);
}

function cut(text: string, maxBytes: number): string {
	if (text.length * MAX_UTF8_BYTES_PER_UTF16_UNIT <= maxBytes) return text;
	let total = 0;
	let end = 0;
	for (const char of text) {
		const code = char.codePointAt(0) ?? 0;
		total += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
		if (total > maxBytes) break;
		end += char.length;
	}
	return text.slice(0, end);
}
