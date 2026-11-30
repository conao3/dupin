// Starts the backdrop demo on a docs page that holds one (components/docs/BackdropDemo.svelte).
// `just web-demo` builds it into public/demo: Rune drawing the panel and dupin-backdrop drawing
// the shader, the crates the app is built from.
const demo = '/demo/app.js';

// The field can appear frames after focus reaches the canvas; `wanted` says whether focus is
// still there, so a late field never pulls back someone who has moved on.
function focusField(deadline: number, wanted: () => boolean) {
	if (!wanted()) return;
	const field = document.querySelector<HTMLElement>(
		'[data-rune-a11y] [aria-label="Search backdrops"]',
	);
	if (field) field.focus({ preventScroll: true });
	else if (performance.now() < deadline) requestAnimationFrame(() => focusField(deadline, wanted));
}

// Rune keeps Tab inside its app, cycling back to the only field, so a keyboard user who is in
// the demo couldn't leave it. Tab and Shift+Tab there go to the page's next and previous stops.
function leaveOnTab(event: KeyboardEvent, stage: HTMLElement) {
	if (event.key !== 'Tab' || event.altKey || event.ctrlKey || event.metaKey) return;
	const active = document.activeElement;
	const inDemo =
		stage.contains(active) ||
		active?.closest('[data-rune-a11y]') ||
		active?.getAttribute('aria-label') === 'Search backdrops';
	if (!inDemo) return;
	const stops = [
		...document.querySelectorAll<HTMLElement>(
			'a[href], button, input, select, textarea, [tabindex]',
		),
	].filter(
		(el) =>
			el.tabIndex >= 0 &&
			!stage.contains(el) &&
			!el.closest('[data-rune-a11y]') &&
			el.getClientRects().length > 0,
	);
	const after = (el: HTMLElement) =>
		stage.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING;
	const next = event.shiftKey ? stops.filter((el) => !after(el)).at(-1) : stops.find(after);
	if (!next) return;
	event.preventDefault();
	event.stopImmediatePropagation();
	next.focus();
}

function fail(stage: HTMLElement, reason: string) {
	const note = stage.querySelector('figcaption');
	if (note)
		note.textContent = `This browser couldn't start WebGPU or WebGL2, so the demo can't draw (${reason}).`;
}

export function startBackdropDemo(stage: HTMLElement) {
	const canvas = stage.querySelector<HTMLCanvasElement>('canvas');
	if (!canvas) return;
	window.addEventListener('keydown', (event) => leaveOnTab(event, stage), { capture: true });
	// A reader comes here to read, so the demo waits to be clicked or tabbed into. Focus that lands
	// on the canvas goes on to the field inside it, so typing works as in the panel. During a click
	// that hand-off leaves the field's mirror holding focus with the browser's ring around it, so a
	// click's waits until the click is over.
	const toField = () =>
		focusField(performance.now() + 1000, () => document.activeElement === canvas);
	let pointing = false;
	canvas.addEventListener('pointerdown', () => (pointing = true), { capture: true });
	canvas.addEventListener('pointerup', () => {
		pointing = false;
		requestAnimationFrame(toField);
	});
	canvas.addEventListener('focus', () => {
		if (!pointing) toField();
	});
	canvas.addEventListener('runegpufallback', (event) => {
		fail(stage, (event as CustomEvent<{ reason?: string }>).detail?.reason ?? 'no GPU');
	});
	import(/* @vite-ignore */ demo)
		.then((module: { default: () => Promise<unknown> }) => module.default())
		.catch((error: unknown) => fail(stage, String(error)));
}
