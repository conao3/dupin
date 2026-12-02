const ROWS = 5000;
const MAX_ROWS_PER_ANSWER = 500;

const first = [
	'Terminal',
	'Safari',
	'Rust',
	'Notes',
	'Archive',
	'Budget',
	'Calendar',
	'Draft',
	'Invoice',
	'Journal',
];
const second = [
	'settings',
	'history',
	'report',
	'backup',
	'project',
	'review',
	'summary',
	'export',
	'meeting',
	'release',
];
const places = ['Work', 'Home', 'Shared', 'Personal', 'Team'];

function row(index) {
	const a = first[(index * 7) % first.length];
	const b = second[(index * 13) % second.length];
	const place = places[index % places.length];
	return {
		id: `row-${index}`,
		title: `${a} ${b} ${index}`,
		subtitle: `${place} · item ${index} of ${ROWS}`,
		keywords: [place.toLowerCase(), b],
		text: `${a} ${b} ${index}`,
	};
}

export function items(ctx) {
	const start = ctx.reason === 'more' ? Number(ctx.cursor) : 0;
	const end = Math.min(start + MAX_ROWS_PER_ANSWER, ROWS);
	const rows = [];
	for (let index = start; index < end; index += 1) rows.push(row(index));
	const more = end < ROWS;
	return start === 0
		? { items: rows, cursor: String(end), more }
		: { type: 'update', append: rows, cursor: String(end), more };
}
