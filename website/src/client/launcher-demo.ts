// `just web-demo` builds the launcher and its backdrop into public/demo/launcher.
const demo = '/demo/launcher/app.js';

// The field can appear frames after focus reaches the canvas; `wanted` says whether focus is
// still there, so a late field never pulls back someone who has moved on.
function focusField(deadline: number, wanted: () => boolean) {
	if (!wanted()) return;
	const field = document.querySelector<HTMLElement>('[data-rune-a11y] [role="textbox"]');
	if (field) field.focus({ preventScroll: true });
	else if (performance.now() < deadline) requestAnimationFrame(() => focusField(deadline, wanted));
}

// What Tab can reach, in document order: focusable, not disabled, shown, and not inert (the home
// page's hidden tabs are).
function tabStops(): HTMLElement[] {
	return [
		...document.querySelectorAll<HTMLElement>(
			'a[href], button, input, select, textarea, summary, [tabindex], [contenteditable]',
		),
	].filter(
		(el) =>
			el.tabIndex >= 0 &&
			!(el as HTMLButtonElement).disabled &&
			!el.closest('[inert]') &&
			// Not checkVisibility(), which Safari only has from 17.4 and the WebGL2 fallback
			// reaches older ones.
			el.getClientRects().length > 0 &&
			getComputedStyle(el).visibility === 'visible',
	);
}

// Rune keeps Tab inside its app, cycling back to the only field, so a keyboard user who is in
// the demo couldn't leave it. Tab and Shift+Tab there go to the stops after and before the
// panel, which include the demo's own caption.
function leaveOnTab(event: KeyboardEvent, panel: HTMLElement) {
	if (event.key !== 'Tab' || event.altKey || event.ctrlKey || event.metaKey) return;
	const active = document.activeElement;
	// Typing goes through fields Rune adds straight to <body>, or to a form there, where the
	// page keeps none of its own; a page holds one Rune app, so they are the demo's.
	const proxy =
		(active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement) &&
		(active.parentElement === document.body ||
			active.parentElement?.parentElement === document.body);
	if (!panel.contains(active) && !proxy) return;
	const after = (el: HTMLElement) =>
		panel.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING;
	const outside = tabStops().filter((el) => !panel.contains(el));
	const order = event.shiftKey
		? outside.filter((el) => !after(el)).reverse()
		: outside.filter(after);
	// Rune still gets the key when nothing outside takes focus, so Tab is never swallowed.
	for (const el of order) {
		el.focus();
		if (document.activeElement !== el) continue;
		event.preventDefault();
		event.stopImmediatePropagation();
		return;
	}
}

// The page's picture of the panel, where the component keeps one, stands in while the demo
// isn't drawing.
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
	// Rune styles the canvas inline, `display` included, and puts its accessibility mirror beside
	// it, so the page shows and hides them both through the element that holds them.
	const panel = stage.querySelector<HTMLElement>('[data-demo-panel]');
	const canvas = panel?.querySelector('canvas');
	if (!panel || !canvas) return;
	window.addEventListener('keydown', (event) => leaveOnTab(event, panel), { capture: true });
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
				// Rune lays the app out in the canvas, so it is shown before the app mounts.
				showDemo(stage, true);
				module.mount(stage.dataset.launcherDemo === 'backdrops');
				// The shader animates only while the panel can be seen: in view, and not in a tab
				// the page has made inert.
				let inView = true;
				const update = () => module.set_on_screen(inView && !panel.closest('[inert]'));
				new IntersectionObserver(([entry]) => {
					inView = entry?.isIntersecting ?? inView;
					update();
				}).observe(panel);
				new MutationObserver(update).observe(document.body, {
					subtree: true,
					attributes: true,
					attributeFilter: ['inert'],
				});
			},
		)
		.catch((error: unknown) => fail(stage, String(error)));
}
