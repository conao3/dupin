export function cyrb53(text: string): string {
	let h1 = 0xdeadbeef;
	let h2 = 0x41c6ce57;
	for (let index = 0; index < text.length; index++) {
		const code = text.charCodeAt(index);
		h1 = Math.imul(h1 ^ code, 2654435761);
		h2 = Math.imul(h2 ^ code, 1597334677);
	}
	h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
	h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
	return (4294967296 * (2097151 & h2) + (h1 >>> 0)).toString(36);
}

export function utf8(text: string): number {
	const wide = text.replace(/[^\u0080-￿]+/g, '');
	let bytes = text.length - wide.length;
	for (let index = 0; index < wide.length; index++) {
		const code = wide.charCodeAt(index);
		if (code < 0x800) bytes += 2;
		else if (code >= 0xd800 && code < 0xdc00 && (wide.charCodeAt(index + 1) & 0xfc00) === 0xdc00) {
			bytes += 4;
			index++;
		} else bytes += 3;
	}
	return bytes;
}

export function clip(text: string, bytes: number, chars = Infinity, more = ''): string {
	let end = text.length;
	if (chars < text.length) {
		let count = 0;
		end = 0;
		for (const char of text) {
			if (count === chars) break;
			end += char.length;
			count++;
		}
	}
	if (end === text.length && utf8(text) <= bytes) return text;
	const room = bytes - utf8(more);
	let low = 0;
	let high = end;
	while (low < high) {
		const middle = Math.ceil((low + high) / 2);
		if (utf8(text.slice(0, middle)) <= room) low = middle;
		else high = middle - 1;
	}
	if (low > 0 && (text.charCodeAt(low - 1) & 0xfc00) === 0xd800) low--;
	return low === 0 ? '' : `${text.slice(0, low)}${more}`;
}

export function line(text: string, chars: number): string {
	let shown = '';
	for (const word of text.split(/\s+/u)) {
		if (!word) continue;
		shown = shown ? `${shown} ${word}` : word;
		if (shown.length >= chars && Array.from(shown).length >= chars) break;
	}
	return shown;
}

export function plural(count: number, one: string, many: string): string {
	return `${count} ${count === 1 ? one : many}`;
}

export function finderSize(bytes: number): string {
	const units = ['KB', 'MB', 'GB', 'TB'];
	if (bytes < 1000) return `${bytes} B`;
	let value = bytes / 1000;
	let unit = 0;
	while (value >= 999.95 && unit + 1 < units.length) {
		value /= 1000;
		unit++;
	}
	return `${value < 10 ? value.toFixed(1) : value.toFixed(0)} ${units[unit]}`;
}

export function lines(text: string): number {
	const parts = text.split(/\r?\n/u);
	return parts.at(-1) === '' ? parts.length - 1 : parts.length;
}
