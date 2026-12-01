// Starts the Appearance settings demo on a docs page that holds one
// (components/docs/AppearanceDemo.svelte). `just web-demo` builds it into public/demo/appearance:
// Settings' own Appearance page (crates/dupin-settings), drawn by Rune over settings kept in memory.
import { tabStops } from './launcher-demo.ts';
import { watchOnScreen } from './on-screen.ts';

const demo = '/demo/appearance/app.js';

type Demo = {
	default: () => Promise<unknown>;
	/** Focuses the demo's first control, or with `back` its last. */
	enter: (back: boolean) => void;
	set_on_screen: (onScreen: boolean) => void;
};

// Whether `el` is the demo's own: its canvas, or what Rune adds to the page for it (a menu, the
// mirror of its focused control).
function inDemo(stage: HTMLElement, el: Element | null) {
	return !!el && (stage.contains(el) || !!el.closest('[data-rune-menu], [data-rune-a11y]'));
}

// Where Tab goes from the demo: the page's next stop after it, or with `back` the last before it.
function stopBeside(stage: HTMLElement, back: boolean) {
	const stops = tabStops().filter((el) => !inDemo(stage, el));
	const after = (el: HTMLElement) =>
		stage.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING;
	return back ? stops.filter((el) => !after(el)).at(-1) : stops.find(after);
}

// The screenshot stays, and says why it is one.
function fail(stage: HTMLElement, reason: string) {
	stage.removeAttribute('data-live');
	const caption = stage.querySelector('[data-caption="still"]');
	if (caption)
		caption.textContent = `Settings → Appearance in the app. The live page couldn't start in this browser (${reason}), so this is a screenshot.`;
}

export function startAppearanceDemo(stage: HTMLElement) {
	const canvas = stage.querySelector<HTMLCanvasElement>('canvas');
	if (!canvas) return;
	let live: Demo | undefined;

	// Rune keeps its own focus, wherever a visitor last left it. When Tab brings the page's focus
	// onto the canvas, the demo is told which end it came in at: its first control, or its last for
	// Shift+Tab from below. The browser moves focus during the keydown, so the note of the key is
	// gone by the next task, and focus that comes back another way (a click, a closing menu,
	// the window) leaves Rune's focus where it was.
	let arriving: { back: boolean } | undefined;
	window.addEventListener(
		'keydown',
		(event) => {
			if (event.key !== 'Tab' || inDemo(stage, document.activeElement)) return;
			arriving = { back: event.shiftKey };
			setTimeout(() => (arriving = undefined));
		},
		{ capture: true },
	);
	canvas.addEventListener('focus', () => {
		if (arriving && live) live.enter(arriving.back);
	});
	// Rune wraps Tab from its last control to its first, so a keyboard user couldn't leave. The demo
	// says when Tab goes past either end, and it goes on to the page's next or previous stop: in a
	// task of its own, since Rune takes focus back to its canvas as it finishes with the key.
	canvas.addEventListener('dupinleave', (event) => {
		const back = (event as CustomEvent<{ back?: boolean }>).detail?.back ?? false;
		setTimeout(() => {
			const next = stopBeside(stage, back);
			if (next) next.focus();
			else canvas.blur();
		});
	});
	canvas.addEventListener('runegpufallback', (event) => {
		fail(stage, (event as CustomEvent<{ reason?: string }>).detail?.reason ?? 'no GPU');
	});
	import(/* @vite-ignore */ demo)
		.then(async (module: Demo) => {
			// The page is drawn under the screenshot until its first frame is up.
			canvas.addEventListener(
				'runepresent',
				() => {
					live = module;
					stage.setAttribute('data-live', '');
				},
				{ once: true },
			);
			await module.default();
			watchOnScreen(stage, module.set_on_screen);
		})
		.catch((error: unknown) => fail(stage, String(error)));
}
