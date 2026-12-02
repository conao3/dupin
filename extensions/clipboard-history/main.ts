import { clipboard, items as catalogue, storage } from 'dupin';
import type {
	Action,
	ActionEffect,
	CatalogueItem,
	ClipboardChange,
	HostImage,
	ItemsContext,
	ItemsResult,
	Metadata,
	StoredRecord,
} from 'dupin';
import { decode, encode } from './cursor.ts';
import type { Cursor } from './cursor.ts';
import { clip, cyrb53, finderSize, line, lines, plural, utf8 } from './text.ts';

interface Preferences {
	retention: '1d' | '7d' | '30d' | '90d' | 'forever';
	includeImages: boolean;
	includeFiles: boolean;
	maxEntries: number;
}

type CopiedFile = {
	path: string;
	name: string;
	folder?: string;
	size?: number;
	handle?: string;
};

type Stored = (
	| { kind: 'text'; text: string; source?: string }
	| { kind: 'image'; width: number; height: number; size: number; source?: string }
	| { kind: 'files'; files: CopiedFile[]; source?: string }
	| { kind: 'removed'; ids: string[] }
	| { kind: 'cleared' }
) & { copiedAt: number; seq?: number };

type Copy = Extract<Stored, { kind: 'text' | 'image' | 'files' }>;

const DAY_MS = 864e5;
const RETENTION_MS: Record<Preferences['retention'], number> = {
	'1d': DAY_MS,
	'7d': 7 * DAY_MS,
	'30d': 30 * DAY_MS,
	'90d': 90 * DAY_MS,
	forever: Infinity,
};
const TITLE_CHARS = 200;
const TITLE_BYTES = 512;
const SUBTITLE_BYTES = 2048;
const MATCH_BYTES = 64 * 1024;
const FILE_BYTES = 4096;
const FILE_PATH_COPIES = 2;
const METADATA_BYTES = 512;
const MIN_TITLE_BYTES = 48;
const ROW_BYTES = 480;
const TYPICAL_MIN_ROW = ROW_BYTES + MIN_TITLE_BYTES + 32;
const LARGEST_MIN_ROW =
	ROW_BYTES + MIN_TITLE_BYTES + SUBTITLE_BYTES + FILE_PATH_COPIES * FILE_BYTES;
const PART_BYTES = 960 * 1024;
const CATALOGUE_BYTES = 8 * 1024 * 1024 - 256 * 1024;
const LOAD_BYTES = 6.5 * 1024 * 1024;
const PAGE = 200;
const PART_ROWS = 500;
const MAX_DELETES_PER_CALL = 150;
const MAX_TRIM = 100;
const MAX_EVICTIONS = 32;
const RETENTION_RECHECK_SECONDS = 3600;

function preferences(context: { preferences: Readonly<Record<string, unknown>> }): Preferences {
	return context.preferences as unknown as Preferences;
}

function data(record: StoredRecord): Stored {
	return record.data as unknown as Stored;
}

function isCopy(stored: Stored): stored is Copy {
	return stored.kind === 'text' || stored.kind === 'image' || stored.kind === 'files';
}

function kept(stored: Stored, prefs: Preferences, cutoff: number): stored is Copy {
	return (
		isCopy(stored) &&
		stored.copiedAt >= cutoff &&
		(stored.kind !== 'image' || prefs.includeImages) &&
		(stored.kind !== 'files' || prefs.includeFiles)
	);
}

function cutoffOf(prefs: Preferences): number {
	return Date.now() - RETENTION_MS[prefs.retention];
}

interface View {
	title: string;
	subtitle: string;
	match: string;
	file?: string;
	image?: HostImage;
	metadata?: Metadata[];
}

const PICTURE = /\.(png|jpe?g|heic|heif|tiff?)$/iu;

function view(record: StoredRecord, copy: Copy): View {
	switch (copy.kind) {
		case 'text': {
			const count = lines(copy.text);
			return {
				title: line(copy.text, TITLE_CHARS),
				subtitle:
					count > 1
						? plural(count, 'line', 'lines')
						: plural(Array.from(copy.text).length, 'character', 'characters'),
				match: copy.text,
			};
		}
		case 'image': {
			const dimensions = `${copy.width}×${copy.height}`;
			const shown = finderSize(copy.size);
			const blob = record.blobs[0]?.handle;
			return {
				title: `Image · ${dimensions} PNG`,
				subtitle: [shown, copy.source].filter(Boolean).join(' · '),
				match: [
					'image png',
					`${dimensions} ${copy.width}x${copy.height}`,
					shown,
					copy.source ?? '',
				].join('\n'),
				...(blob
					? {
							image: blob,
							metadata: details([
								['Dimensions', dimensions],
								['Size', shown],
								['Copied from', copy.source],
							]),
						}
					: {}),
			};
		}
		case 'files': {
			const [first] = copy.files;
			const file = utf8(first.path) <= FILE_BYTES ? first.path : undefined;
			const picture =
				file && first.handle && PICTURE.test(first.name)
					? { path: first.path, handle: first.handle }
					: undefined;
			const shown = first.size === undefined ? undefined : finderSize(first.size);
			const alone = copy.files.length === 1;
			return {
				title: copy.files.map((file) => file.name).join(', '),
				subtitle: alone
					? [first.folder, shown].filter(Boolean).join(' · ')
					: plural(copy.files.length, 'file', 'files'),
				match: copy.files.map((file) => file.path).join('\n'),
				file,
				...(picture ? { image: picture } : {}),
				...(picture && alone
					? {
							metadata: details([
								['Folder', first.folder],
								['Size', shown],
							]),
						}
					: {}),
			};
		}
	}
}

function details(entries: [string, string | undefined][]): Metadata[] {
	return entries.flatMap(([label, text]) => {
		const shown = text && clip(text.replace(/\p{Cc}/gu, ' '), METADATA_BYTES);
		return shown ? [{ label, text: shown }] : [];
	});
}

function imageCost(image: HostImage | undefined): number {
	if (image === undefined) return 0;
	return typeof image === 'string' ? utf8(image) : utf8(image.path) + utf8(image.handle);
}

function detailCost(image: HostImage | undefined, metadata: Metadata[] | undefined): number {
	if (!metadata) return 0;
	return (
		imageCost(image) +
		metadata.reduce((sum, entry) => sum + utf8(entry.label) + utf8(entry.text), 0)
	);
}

function fixedCost(shown: View): number {
	return (
		ROW_BYTES +
		utf8(clip(shown.subtitle, SUBTITLE_BYTES)) +
		FILE_PATH_COPIES * utf8(shown.file ?? '') +
		imageCost(shown.image) +
		detailCost(shown.image, shown.metadata)
	);
}

function minCost(shown: View): number {
	return fixedCost(shown) + Math.min(MIN_TITLE_BYTES, utf8(shown.title));
}

function cost(item: CatalogueItem): number {
	return (
		ROW_BYTES +
		utf8(item.title) +
		utf8(item.subtitle ?? '') +
		utf8(item.matchText ?? '') +
		FILE_PATH_COPIES * utf8(item.file ?? '') +
		imageCost(item.image) +
		detailCost(item.detail?.image, item.detail?.metadata)
	);
}

function row(record: StoredRecord, copy: Copy, shown: View, room: number): CatalogueItem | null {
	const fixed = fixedCost(shown);
	if (room < minCost(shown)) return null;
	const title = clip(shown.title, Math.min(TITLE_BYTES, room - fixed), TITLE_CHARS, '…');
	const matchText = clip(shown.match, Math.min(MATCH_BYTES, room - fixed - utf8(title)));
	const ref = { id: record.id };
	const needsFile = copy.kind === 'files' ? { needsFile: true } : {};
	const actions: Action[] = [
		{ title: 'Copy', run: 'copy', data: ref, ...needsFile },
		{ title: 'Paste', run: 'paste', data: ref, alternate: true, ...needsFile },
	];
	if (shown.file) actions.push({ title: 'Reveal in Finder', reveal: shown.file });
	actions.push(
		{ title: 'Delete from History', run: 'remove', data: ref },
		{ title: 'Clear History', run: 'clear', confirm: 'Clear the whole clipboard history?' },
	);
	return {
		id: record.id,
		time: copy.copiedAt,
		title,
		subtitle: clip(shown.subtitle, SUBTITLE_BYTES),
		...(matchText ? { matchText } : {}),
		...(shown.file ? { file: shown.file } : {}),
		...(shown.image ? { image: shown.image } : {}),
		...(shown.image && shown.metadata
			? { detail: { image: shown.image, metadata: shown.metadata } }
			: {}),
		actions,
	};
}

function seqOf(record: StoredRecord): number {
	return data(record).seq ?? 0;
}

async function deleteKeepingNewestSeq(
	record: StoredRecord,
	stored: Stored,
	newest: string | undefined,
): Promise<void> {
	await storage.delete(record.id);
	if (record.id !== newest) return;
	await storage.put({ kind: 'removed', ids: [], copiedAt: Date.now(), seq: stored.seq ?? 0 });
}

async function load(from: Cursor | null, prefs: Preferences): Promise<ItemsResult> {
	const cutoff = cutoffOf(prefs);
	const expected =
		from?.expectedRows ?? Math.min(prefs.maxEntries, (await storage.usage()).entries);
	let seq = from?.newestSeq ?? 0;
	let oldest = from?.oldestKept ?? Number.MAX_SAFE_INTEGER;
	let bytes = from?.rowBytes ?? 0;
	let listed = from?.listedRows ?? 0;
	let before = from?.storageCursor;
	const part = (from?.partsSent ?? 0) + 1;
	const rows: CatalogueItem[] = [];
	let partBytes = 0;
	let deletes = 0;
	let done = false;
	listing: for (;;) {
		const limit = Math.min(
			PAGE,
			PART_ROWS - rows.length,
			Math.floor((PART_BYTES - partBytes) / LARGEST_MIN_ROW),
		);
		if (limit <= 0) break;
		const page = await storage.list({ before, limit });
		const newest = before === undefined ? page.records[0]?.id : undefined;
		const shown: { record: StoredRecord; copy: Copy; view: View; min: number }[] = [];
		for (const record of page.records) {
			const stored = data(record);
			seq = Math.max(seq, stored.seq ?? 0);
			if (kept(stored, prefs, cutoff) && listed + shown.length < prefs.maxEntries) {
				const copyView = view(record, stored);
				shown.push({ record, copy: stored, view: copyView, min: minCost(copyView) });
			} else if (deletes < MAX_DELETES_PER_CALL && (isCopy(stored) || record.id !== newest)) {
				await deleteKeepingNewestSeq(record, stored, newest);
				deletes++;
			}
		}
		let pageReserve = shown.reduce((sum, entry) => sum + entry.min, 0);
		const later = Math.max(0, expected - listed - shown.length) * TYPICAL_MIN_ROW;
		for (const entry of shown) {
			pageReserve -= entry.min;
			const room = Math.min(
				PART_BYTES - partBytes - pageReserve,
				Math.max(entry.min, LOAD_BYTES - bytes - pageReserve - later),
				CATALOGUE_BYTES - bytes - pageReserve,
			);
			const item = row(entry.record, entry.copy, entry.view, room);
			if (!item) {
				done = true;
				break listing;
			}
			const spent = cost(item);
			rows.push(item);
			partBytes += spent;
			bytes += spent;
			listed++;
			oldest = Math.min(oldest, entry.copy.copiedAt);
		}
		before = page.next;
		if (!before) {
			done = true;
			break;
		}
	}
	const cursor: Cursor = done
		? { newestSeq: seq, oldestKept: oldest, rowBytes: bytes }
		: {
				newestSeq: seq,
				oldestKept: oldest,
				rowBytes: bytes,
				expectedRows: expected,
				listedRows: listed,
				partsSent: part,
				storageCursor: before,
			};
	const answer = { cursor: encode(cursor), more: !done, ttl: RETENTION_RECHECK_SECONDS };
	return from ? { ...answer, type: 'update', append: rows } : { ...answer, items: rows };
}

async function changes(cursor: Cursor, prefs: Preferences): Promise<ItemsResult | null> {
	const page = await storage.list({ limit: PAGE });
	if (page.records.length === 0) {
		return {
			items: [],
			cursor: encode({ newestSeq: 0, oldestKept: Number.MAX_SAFE_INTEGER, rowBytes: 0 }),
			ttl: RETENTION_RECHECK_SECONDS,
		};
	}
	const fresh = page.records.filter((record) => seqOf(record) > cursor.newestSeq);
	if (fresh.length === page.records.length && page.next) return null;
	const cutoff = cutoffOf(prefs);
	const shown: { record: StoredRecord; copy: Copy; view: View; min: number }[] = [];
	const remove: string[] = [];
	const notes: string[] = [];
	let seq = cursor.newestSeq;
	for (const record of fresh) {
		const stored = data(record);
		seq = Math.max(seq, stored.seq ?? 0);
		if (stored.kind === 'cleared') return null;
		if (stored.kind === 'removed') {
			remove.push(...stored.ids);
			notes.push(record.id);
			continue;
		}
		remove.push(record.id);
		if (kept(stored, prefs, cutoff)) {
			const copyView = view(record, stored);
			shown.push({ record, copy: stored, view: copyView, min: minCost(copyView) });
		}
	}
	const removed = [...new Set(remove)];
	if (removed.length > PART_ROWS || shown.length > PART_ROWS) return null;
	const prepend: CatalogueItem[] = [];
	let reserve = shown.reduce((sum, entry) => sum + entry.min, 0);
	let used = 0;
	let oldest = cursor.oldestKept;
	for (const entry of shown) {
		reserve -= entry.min;
		const room = Math.min(PART_BYTES - used, CATALOGUE_BYTES - cursor.rowBytes - used) - reserve;
		const item = row(entry.record, entry.copy, entry.view, room);
		if (!item) return null;
		used += cost(item);
		prepend.push(item);
		oldest = Math.min(oldest, entry.copy.copiedAt);
	}
	for (const id of notes) if (id !== page.records[0].id) await storage.delete(id);
	const next: Cursor = { newestSeq: seq, oldestKept: oldest, rowBytes: cursor.rowBytes + used };
	return {
		type: 'update',
		prepend,
		remove: removed,
		cursor: encode(next),
		ttl: RETENTION_RECHECK_SECONDS,
	};
}

export async function items(ctx: ItemsContext): Promise<ItemsResult> {
	const prefs = preferences(ctx);
	const cursor = decode(ctx.cursor);
	if (ctx.reason === 'more' && cursor) return load(cursor, prefs);
	if (ctx.reason === 'invalidated' && cursor) {
		const update = await changes(cursor, prefs);
		if (update) return update;
	}
	if (ctx.reason === 'expired' && cursor && cursor.oldestKept >= cutoffOf(prefs)) {
		return { type: 'update', cursor: ctx.cursor ?? undefined, ttl: RETENTION_RECHECK_SECONDS };
	}
	return load(null, prefs);
}

function stored(
	change: ClipboardChange,
	prefs: Preferences,
): { data: Copy; key: string; blob?: string } | null {
	const copiedAt = Date.now();
	const source = typeof change.source === 'string' ? change.source : undefined;
	switch (change.type) {
		case 'text':
		case 'url': {
			const text = change.type === 'text' ? change.text : change.url;
			if (!text.trim() || change.truncated) return null;
			return {
				data: { kind: 'text', text, copiedAt, source },
				key: `text:${text.length}:${cyrb53(text)}`,
			};
		}
		case 'image': {
			const { width, height, size, blob } = change as {
				width?: unknown;
				height?: unknown;
				size?: unknown;
				blob?: unknown;
			};
			if (!prefs.includeImages || typeof blob !== 'string') return null;
			if (typeof width !== 'number' || typeof height !== 'number' || typeof size !== 'number')
				return null;
			return {
				data: { kind: 'image', width, height, size, copiedAt, source },
				key: `image:${width}x${height}:${size}`,
				blob,
			};
		}
		case 'files': {
			if (!prefs.includeFiles || change.files.length === 0) return null;
			const files = change.files.map((file) => {
				const { path, name, folder, size, handle } = file as CopiedFile;
				return { path, name, folder, size, handle };
			});
			return {
				data: { kind: 'files', files, copiedAt, source },
				key: `files:${cyrb53(files.map((file) => file.path).join('\n'))}`,
			};
		}
	}
}

async function everything(): Promise<StoredRecord[]> {
	const records: StoredRecord[] = [];
	let before: string | undefined;
	do {
		const page = await storage.list({ before, limit: PAGE });
		records.push(...page.records);
		before = page.next;
	} while (before);
	return records;
}

async function newestSeq(): Promise<number> {
	const [newest] = (await storage.list({ limit: 1 })).records;
	return newest ? seqOf(newest) : 0;
}

function evictable(records: StoredRecord[], kind: Copy['kind']): StoredRecord[] {
	const oldestFirst = [...records].reverse().filter((record) => isCopy(data(record)));
	const images = oldestFirst.filter((record) => data(record).kind === 'image');
	if (kind === 'image') return images;
	return [...images, ...oldestFirst.filter((record) => data(record).kind !== 'image')];
}

async function trim(records: StoredRecord[], prefs: Preferences): Promise<string[]> {
	const extra = records
		.filter((record) => isCopy(data(record)))
		.slice(prefs.maxEntries, prefs.maxEntries + MAX_TRIM);
	for (const record of extra) await storage.delete(record.id);
	return extra.map((record) => record.id);
}

interface Room {
	kind: Copy['kind'];
	gone: Set<string>;
	records?: StoredRecord[];
	victims?: StoredRecord[];
}

function quotaExceeded(error: unknown): boolean {
	return (error as { code?: string }).code === 'quota-exceeded';
}

async function withRoom<T>(room: Room, write: () => Promise<T>): Promise<T> {
	for (;;) {
		try {
			return await write();
		} catch (error) {
			if (!quotaExceeded(error) || room.gone.size >= MAX_EVICTIONS) throw error;
			room.records ??= await everything();
			room.victims ??= evictable(room.records, room.kind);
			const victim = room.victims.shift();
			if (!victim) throw error;
			await storage.delete(victim.id);
			room.gone.add(victim.id);
		}
	}
}

export const events = {
	async clipboard(
		change: ClipboardChange,
		ctx: { preferences: Readonly<Record<string, unknown>> },
	) {
		const prefs = preferences(ctx);
		const copy = stored(change, prefs);
		if (!copy) return;
		let seq = (await newestSeq()) + 1;
		const room: Room = { kind: copy.data.kind, gone: new Set() };
		try {
			let added: StoredRecord;
			try {
				added = await withRoom(room, () =>
					storage.put(
						{ ...copy.data, seq },
						{ key: copy.key, blobs: copy.blob ? [copy.blob] : [] },
					),
				);
			} catch (error) {
				if (copy.data.kind === 'image' && quotaExceeded(error)) return;
				throw error;
			}
			seq++;
			let records = room.records && [
				added,
				...room.records.filter((record) => record.id !== added.id && !room.gone.has(record.id)),
			];
			if (!records && (await storage.usage()).entries > prefs.maxEntries)
				records = await everything();
			if (records) for (const id of await trim(records, prefs)) room.gone.add(id);
		} finally {
			if (room.gone.size > 0) {
				await withRoom(room, () =>
					storage.put({ kind: 'removed', ids: [...room.gone], copiedAt: Date.now(), seq }),
				);
			}
			catalogue.invalidate();
		}
	},
};

async function putBack(id: string): Promise<ActionEffect | null> {
	const record = await storage.get(id);
	const copy = record ? data(record) : undefined;
	if (!record || !copy || !isCopy(copy))
		return { type: 'toast', text: 'That copy is no longer in the clipboard history.' };
	switch (copy.kind) {
		case 'text':
			await clipboard.write({ type: 'text', text: copy.text });
			break;
		case 'image':
			await clipboard.write({ type: 'image', blob: record.blobs[0].handle });
			break;
		case 'files':
			await clipboard.write({
				type: 'files',
				files: copy.files.map(({ path, handle }) => ({ path, handle: handle ?? '' })),
			});
			break;
	}
	return null;
}

export const actions = {
	async copy({ id }: { id: string }): Promise<ActionEffect> {
		return (await putBack(id)) ?? { type: 'hide' };
	},
	async paste({ id }: { id: string }): Promise<ActionEffect> {
		return (await putBack(id)) ?? { type: 'paste' };
	},
	async remove({ id }: { id: string }): Promise<void> {
		const seq = (await newestSeq()) + 1;
		await storage.delete(id);
		await storage.put({ kind: 'removed', ids: [id], copiedAt: Date.now(), seq });
		catalogue.invalidate();
	},
	async clear(): Promise<ActionEffect> {
		const seq = (await newestSeq()) + 1;
		await storage.clear();
		await storage.put({ kind: 'cleared', copiedAt: Date.now(), seq });
		catalogue.invalidate();
		return { type: 'toast', text: 'Cleared the clipboard history' };
	},
};
