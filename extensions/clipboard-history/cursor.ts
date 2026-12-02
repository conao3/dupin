export interface Cursor {
	newestSeq: number;
	oldestKept: number;
	rowBytes: number;
	expectedRows?: number;
	listedRows?: number;
	partsSent?: number;
	storageCursor?: string;
}

interface WireCursor {
	s: number;
	o: number;
	b: number;
	n?: number;
	l?: number;
	p?: number;
	c?: string;
}

export function encode(cursor: Cursor): string {
	return JSON.stringify({
		s: cursor.newestSeq,
		o: cursor.oldestKept,
		b: cursor.rowBytes,
		n: cursor.expectedRows,
		l: cursor.listedRows,
		p: cursor.partsSent,
		c: cursor.storageCursor,
	} satisfies WireCursor);
}

export function decode(cursor: string | null): Cursor | null {
	if (!cursor) return null;
	try {
		const parsed = JSON.parse(cursor) as WireCursor;
		if (typeof parsed.s !== 'number' || typeof parsed.b !== 'number') return null;
		return {
			newestSeq: parsed.s,
			oldestKept: parsed.o,
			rowBytes: parsed.b,
			expectedRows: parsed.n,
			listedRows: parsed.l,
			partsSent: parsed.p,
			storageCursor: parsed.c,
		};
	} catch {
		return null;
	}
}
