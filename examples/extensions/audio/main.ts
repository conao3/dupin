import { audio, DupinError, items as catalogue } from 'dupin';
import type {
	Action,
	ActionEffect,
	Actions,
	AudioDevice,
	AudioTransport,
	CatalogueItem,
	ItemsResult,
} from 'dupin';

const TTL_SECONDS = 2;
const VOLUME_STEP = 0.1;
const MAX_ID_BYTES = 128;

type Direction = 'output' | 'input';

interface Use {
	direction: Direction;
	id: string;
	name: string;
}

interface Change {
	id: string;
	name: string;
}

const TRANSPORTS: Record<AudioTransport, string> = {
	'built-in': 'Built-in',
	bluetooth: 'Bluetooth',
	usb: 'USB',
	airplay: 'AirPlay',
	hdmi: 'HDMI',
	displayport: 'DisplayPort',
	thunderbolt: 'Thunderbolt',
	firewire: 'FireWire',
	pci: 'PCI',
	virtual: 'Virtual',
	aggregate: 'Aggregate',
	continuity: 'Continuity',
	other: 'Other',
};

function icon(device: AudioDevice, direction: Direction): `sf:${string}` {
	if (device.transport === 'bluetooth') return 'sf:headphones';
	if (device.transport === 'airplay') return 'sf:airplayaudio';
	if (device.transport === 'continuity') return 'sf:iphone';
	if (device.transport === 'hdmi' || device.transport === 'displayport') return 'sf:display';
	return direction === 'output' ? 'sf:speaker.wave.2' : 'sf:mic';
}

function percent(volume: number): string {
	return `${Math.round(volume * 100)}%`;
}

export function stepped(volume: number, direction: 1 | -1): number {
	const steps = (volume + (direction * VOLUME_STEP) / 2) / VOLUME_STEP;
	const next = direction > 0 ? Math.ceil(steps - 1e-6) : Math.floor(steps + 1e-6);
	return Math.min(1, Math.max(0, Math.round(next * VOLUME_STEP * 100) / 100));
}

const MAX_TENTHS = 3;

function utf8Bytes(text: string): number {
	let length = 0;
	for (const char of text) {
		const code = char.codePointAt(0) ?? 0;
		length += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
	}
	return length;
}

function rowId(direction: Direction, id: string): string {
	const plain = `${direction}:${id}`;
	if (utf8Bytes(plain) <= MAX_ID_BYTES) return plain;
	const fnv1a = (seed: number) => {
		let hash = seed;
		for (let index = 0; index < id.length; index++)
			hash = Math.imul(hash ^ id.charCodeAt(index), 0x01000193) >>> 0;
		return hash.toString(16).padStart(8, '0');
	};
	return `${direction}#${fnv1a(0x811c9dc5)}${fnv1a(0x050c5d1f)}`;
}

function row(device: AudioDevice, direction: Direction): CatalogueItem {
	const { id, name } = device;
	const label = direction === 'output' ? 'Output' : 'Input';
	const actions: Action[] = [
		{ title: `Use for ${label}`, run: 'use', data: { direction, id, name } satisfies Use },
	];
	const accessories: CatalogueItem['accessories'] = [];
	if (device.default) accessories.push({ tag: 'Default' });
	if (device.muted) accessories.push({ tag: 'Muted' });
	else if (device.volume !== null) accessories.push({ text: percent(device.volume) });
	if (device.muted !== null) {
		actions.push({
			title: device.muted ? 'Unmute' : 'Mute',
			run: device.muted ? 'unmute' : 'mute',
			data: { id, name } satisfies Change,
		});
	}
	if (device.volume !== null) {
		actions.push(
			{ title: 'Volume Up', run: 'louder', data: { id, name } satisfies Change },
			{ title: 'Volume Down', run: 'quieter', data: { id, name } satisfies Change },
		);
	}
	return {
		id: rowId(direction, id),
		title: name,
		subtitle: `${label} · ${TRANSPORTS[device.transport]}`,
		icon: icon(device, direction),
		keywords: [label, TRANSPORTS[device.transport]],
		accessories,
		actions,
	};
}

export async function items(): Promise<ItemsResult> {
	const { outputs, inputs } = await audio.devices();
	const sections = [
		{ title: 'Output', items: outputs.map((device) => row(device, 'output')) },
		{ title: 'Input', items: inputs.map((device) => row(device, 'input')) },
	].filter((section) => section.items.length > 0);
	if (sections.length === 0)
		return {
			items: [
				{
					id: 'none',
					title: 'No sound devices',
					subtitle: 'macOS lists no output or input',
					actions: [],
				},
			],
			ttl: TTL_SECONDS,
		};
	return { sections, ttl: TTL_SECONDS };
}

function toast(text: string): ActionEffect {
	return { type: 'toast', text };
}

function shownByDupin(error: DupinError): boolean {
	return error.code === 'needs-consent';
}

async function changed(name: string, change: () => Promise<string>): Promise<ActionEffect | void> {
	try {
		return toast(await change());
	} catch (error) {
		if (!(error instanceof DupinError)) throw error;
		if (shownByDupin(error)) return;
		if (error.code === 'not-found') return toast(`${name} is no longer connected`);
		return toast(error.message);
	} finally {
		catalogue.invalidate();
	}
}

async function output(id: string) {
	const { outputs } = await audio.devices();
	return outputs.find((device) => device.id === id);
}

function volume(direction: 1 | -1): Actions[string] {
	return (data) => {
		const { id, name } = data as unknown as Change;
		return changed(name, async () => {
			const device = await output(id);
			if (device === undefined) return `${name} is no longer connected`;
			if (device.volume === null) return `${name} has no volume Dupin can set`;
			const from = device.volume;
			let now = device;
			let target = from;
			for (let attempt = 0; attempt < MAX_TENTHS; attempt++) {
				const next = stepped(target, direction);
				if (next === target) break;
				target = next;
				now = await audio.setVolume({ id, volume: target });
				if (now.volume !== null && (now.volume - from) * direction > 0) break;
			}
			if (target !== from && now.volume === from)
				return `${name} didn't move from ${percent(from)}`;
			const level = now.volume === null ? '' : ` ${percent(now.volume)}`;
			return `${name} volume${level}${now.muted ? ', muted' : ''}`;
		});
	};
}

function mute(muted: boolean): Actions[string] {
	return (data) => {
		const { id, name } = data as unknown as Change;
		return changed(name, async () => {
			const now = await audio.setMuted({ id, muted });
			if (now.muted !== muted) return `macOS hasn't ${muted ? 'muted' : 'unmuted'} ${name} yet`;
			return muted ? `Muted ${name}` : `Unmuted ${name}`;
		});
	};
}

export const actions: Actions = {
	use(data) {
		const { direction, id, name } = data as unknown as Use;
		return changed(name, async () => {
			const now = await audio.setDefault({ direction, id });
			if (!now.default) return `macOS hasn't switched to ${name} yet`;
			return direction === 'output' ? `Playing through ${name}` : `Recording from ${name}`;
		});
	},
	mute: mute(true),
	unmute: mute(false),
	louder: volume(1),
	quieter: volume(-1),
};
