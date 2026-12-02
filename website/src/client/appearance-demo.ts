import { tabStops } from './launcher-demo.ts';
import { watchOnScreen } from './on-screen.ts';

const demo = '/demo/appearance/app.js';

type Demo = {
	default: () => Promise<unknown>;
	enter: (back: boolean) => void;
	set_on_screen: (onScreen: boolean) => void;
};

function inDemo(stage: HTMLElement, el: Element | null) {
	return !!el && (stage.contains(el) || !!el.closest('[data-rune-menu], [data-rune-a11y]'));
}

function stopBeside(stage: HTMLElement, back: boolean) {
	const stops = tabStops().filter((el) => !inDemo(stage, el));
	const after = (el: HTMLElement) =>
		stage.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING;
	return back ? stops.filter((el) => !after(el)).at(-1) : stops.find(after);
}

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

	let tabbingIn: { back: boolean } | undefined;
	window.addEventListener(
		'keydown',
		(event) => {
			if (event.key !== 'Tab' || inDemo(stage, document.activeElement)) return;
			tabbingIn = { back: event.shiftKey };
			setTimeout(() => (tabbingIn = undefined));
		},
		{ capture: true },
	);
	canvas.addEventListener('focus', () => {
		if (tabbingIn && live) live.enter(tabbingIn.back);
	});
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
