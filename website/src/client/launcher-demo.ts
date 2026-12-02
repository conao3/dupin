import { watchOnScreen } from './on-screen.ts';

const demo = '/demo/launcher/app.js';

function focusField(deadline: number, wanted: () => boolean) {
	if (!wanted()) return;
	const field = document.querySelector<HTMLElement>('[data-rune-a11y] [role="textbox"]');
	if (field) field.focus({ preventScroll: true });
	else if (performance.now() < deadline) requestAnimationFrame(() => focusField(deadline, wanted));
}

const isShown = (el: HTMLElement) =>
	el.getClientRects().length > 0 && getComputedStyle(el).visibility === 'visible';

export function tabStops(): HTMLElement[] {
	return [
		...document.querySelectorAll<HTMLElement>(
			'a[href], button, input, select, textarea, summary, [tabindex], [contenteditable]',
		),
	].filter(
		(el) =>
			el.tabIndex >= 0 &&
			!(el as HTMLButtonElement).disabled &&
			!el.closest('[inert]') &&
			isShown(el),
	);
}

function leaveOnTab(event: KeyboardEvent, panel: HTMLElement) {
	if (event.key !== 'Tab' || event.altKey || event.ctrlKey || event.metaKey) return;
	const active = document.activeElement;
	const runeProxy =
		(active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement) &&
		(active.parentElement === document.body ||
			active.parentElement?.parentElement === document.body);
	if (!panel.contains(active) && !runeProxy) return;
	const after = (el: HTMLElement) =>
		panel.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING;
	const outside = tabStops().filter((el) => !panel.contains(el));
	const order = event.shiftKey
		? outside.filter((el) => !after(el)).reverse()
		: outside.filter(after);
	for (const el of order) {
		el.focus();
		if (document.activeElement !== el) continue;
		event.preventDefault();
		event.stopImmediatePropagation();
		return;
	}
}

function showDemo(stage: HTMLElement, drawing: boolean) {
	stage.querySelector('[data-demo-panel]')?.toggleAttribute('hidden', !drawing);
	stage.querySelector('[data-demo-fallback]')?.toggleAttribute('hidden', drawing);
}

function fail(stage: HTMLElement, reason: string) {
	const note = stage.querySelector('figcaption');
	if (note) note.textContent = `The launcher demo couldn't start (${reason}).`;
	showDemo(stage, false);
}

export function startLauncherDemo(stage: HTMLElement) {
	const panel = stage.querySelector<HTMLElement>('[data-demo-panel]');
	const canvas = panel?.querySelector('canvas');
	if (!panel || !canvas) return;
	window.addEventListener('keydown', (event) => leaveOnTab(event, panel), { capture: true });
	const toField = () =>
		focusField(performance.now() + 1000, () => document.activeElement === canvas);
	let pointing = false;
	canvas.addEventListener('pointerdown', () => (pointing = true), { capture: true });
	canvas.addEventListener('pointerup', () => {
		pointing = false;
		requestAnimationFrame(toField);
	});
	canvas.addEventListener('pointercancel', () => (pointing = false));
	canvas.addEventListener('focus', () => {
		if (!pointing) toField();
	});
	canvas.addEventListener('runegpufallback', (event) => {
		fail(stage, (event as CustomEvent<{ reason?: string }>).detail?.reason ?? 'no GPU');
	});
	import(/* @vite-ignore */ demo)
		.then(
			async (module: {
				default: () => Promise<unknown>;
				mount: (backdrops: boolean) => void;
				set_on_screen: (onScreen: boolean) => void;
			}) => {
				await module.default();
				showDemo(stage, true);
				module.mount(stage.dataset.launcherDemo === 'backdrops');
				watchOnScreen(panel, module.set_on_screen);
			},
		)
		.catch((error: unknown) => fail(stage, String(error)));
}
