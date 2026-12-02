import { contacts, DupinError } from 'dupin';
import type {
	Actions,
	CatalogueItem,
	CatalogueList,
	CatalogueUpdate,
	Contact,
	ContactsPage,
	Item,
	ItemsContext,
	Section,
	Views,
} from 'dupin';

const TTL_SECONDS = 300;
const PAGE = 500;
const PART_TEXT_BYTES = 224 * 1024;
const DUPIN_MAX_ROWS = 10_000;
const DUPIN_MAX_PARTS = 29;
const MAX_ROWS = DUPIN_MAX_ROWS - 1;
const MAX_TEXT_BYTES = 7 * 1024 * 1024;
const MAX_PARTS = DUPIN_MAX_PARTS - 1;

const SHOWN_BY_DUPIN = new Set(['needs-consent', 'os-denied']);

const utf8Bytes = (text: string) => encodeURIComponent(text).replace(/%[0-9A-F]{2}/g, '.').length;

function matchText(contact: Contact): string {
	return [
		contact.organization,
		...contact.emails.map((email) => email.address),
		...contact.phones.flatMap((phone) => [phone.number, phone.number.replace(/\D/g, '')]),
	]
		.filter((word) => word)
		.join(' ');
}

function row(contact: Contact): CatalogueItem {
	const text = matchText(contact);
	const subtitle = [contact.organization, contact.emails[0]?.address, contact.phones[0]?.number]
		.filter((part) => part)
		.join(' · ');
	return {
		id: contact.id,
		title: contact.name,
		...(subtitle ? { subtitle } : {}),
		...(text ? { matchText: text } : {}),
		actions: [
			{
				title: 'Show Addresses and Numbers',
				run: 'show',
				data: { id: contact.id, name: contact.name },
			},
			{ title: 'Copy Name', copy: contact.name },
		],
	};
}

interface Progress {
	start: ContactsPage;
	parts: number;
	rows: number;
	text: number;
}

const CUT_ID = 'more-contacts';
const CUT_CURSOR = /^more-contacts:(\d+)$/;

function cutRow(shown: number): CatalogueItem {
	return {
		id: CUT_ID,
		title: `Only the first ${shown} contacts are listed`,
		subtitle: 'Find the rest in Contacts',
		icon: 'sf:ellipsis.circle',
	};
}

function progress(ctx: ItemsContext): Progress {
	const fields = (ctx.reason === 'more' ? (ctx.cursor ?? '') : '').split(':');
	const [parts, rows, text, offset] = fields.slice(0, 4).map(Number);
	const after = fields.slice(4).join(':');
	return {
		start: { offset: offset || 0, after: after || null },
		parts: parts || 0,
		rows: rows || 0,
		text: text || 0,
	};
}

export async function items(ctx: ItemsContext): Promise<CatalogueList | CatalogueUpdate> {
	const cutAt = ctx.reason === 'more' ? CUT_CURSOR.exec(ctx.cursor ?? '') : null;
	if (cutAt) return { type: 'update', append: [cutRow(Number(cutAt[1]))], ttl: TTL_SECONDS };
	const done = progress(ctx);
	try {
		const rows: CatalogueItem[] = [];
		let text = 0;
		let next: ContactsPage | null = done.start;
		const room = () => done.rows + rows.length < MAX_ROWS && done.text + text < MAX_TEXT_BYTES;
		while (next !== null && rows.length < PAGE && text < PART_TEXT_BYTES && room()) {
			const limit = Math.min(PAGE - rows.length, MAX_ROWS - done.rows - rows.length);
			const page = await contacts.list({ ...next, limit });
			for (const contact of page.contacts) {
				const item = row(contact);
				rows.push(item);
				text += utf8Bytes(JSON.stringify(item));
			}
			next = page.next;
		}
		const parts = done.parts + 1;
		const cut = next !== null && (!room() || parts >= MAX_PARTS);
		const shown = done.rows + rows.length;
		let more = {};
		if (cut) {
			if (rows.length < PAGE) rows.push(cutRow(shown));
			else more = { more: true, cursor: `${CUT_ID}:${shown}` };
		} else if (next !== null) {
			const cursor = [parts, shown, done.text + text, next.offset ?? 0, next.after ?? ''];
			more = { more: true, cursor: cursor.join(':') };
		}
		return done.parts === 0
			? { items: rows, ttl: TTL_SECONDS, ...more }
			: { type: 'update', append: rows, ttl: TTL_SECONDS, ...more };
	} catch (error) {
		if (error instanceof DupinError && SHOWN_BY_DUPIN.has(error.code)) return { items: [] };
		throw error;
	}
}

function matches(item: Item, query: string): boolean {
	const words = query.toLowerCase().split(/\s+/).filter(Boolean);
	const text = `${item.title} ${item.subtitle ?? ''}`.toLowerCase();
	return words.every((word) => text.includes(word));
}

function sections(contact: Contact): Section[] {
	const emails: Item[] = contact.emails.map((email, index) => ({
		id: `email-${index}`,
		title: email.address,
		subtitle: email.label ?? 'Email',
		icon: 'sf:envelope',
		url: email.url,
		text: email.address,
	}));
	const phones: Item[] = contact.phones.map((phone, index) => ({
		id: `phone-${index}`,
		title: phone.number,
		subtitle: phone.label ?? 'Phone',
		icon: 'sf:phone',
		url: phone.url,
		text: phone.number,
		actions: [{ title: 'FaceTime', open: phone.facetime }],
	}));
	const card: Item = {
		id: 'contact',
		title: 'Open in Contacts',
		subtitle: contact.name,
		icon: 'sf:person.crop.square',
		url: contact.link,
	};
	return [
		{ title: 'Email', items: emails },
		{ title: 'Phone', items: phones },
		{ title: 'Contacts', items: [card] },
	].filter((section) => section.items.length > 0);
}

export const actions: Actions = {
	show(data) {
		const { id, name } = data as { id: string; name: string };
		return { type: 'push', view: 'contact', title: name, state: { id } };
	},
};

export const views: Views = {
	async contact(ctx) {
		const { id } = ctx.state as { id: string };
		const contact = await contacts.get(id);
		if (contact === null) {
			return { items: [], emptyText: 'This contact is no longer in Contacts' };
		}
		const shown = sections(contact)
			.map((section) => ({
				...section,
				items: section.items.filter((item) => matches(item, ctx.query)),
			}))
			.filter((section) => section.items.length > 0);
		return { sections: shown, emptyText: 'No address or number matches' };
	},
};
