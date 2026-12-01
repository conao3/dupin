// A demo's backdrop shader draws a frame every display refresh while it animates, so the demos
// animate only while the page shows them, as the app's backdrop does only while its panel shows.

// Calls `set` with whether `el` can be seen: in view, and not in a part of the page made inert
// (the home page's hidden tabs are), and again whenever that changes.
export function watchOnScreen(el: HTMLElement, set: (onScreen: boolean) => void) {
	let inView = true;
	const update = () => set(inView && !el.closest('[inert]'));
	new IntersectionObserver(([entry]) => {
		inView = entry?.isIntersecting ?? inView;
		update();
	}).observe(el);
	new MutationObserver(update).observe(document.body, {
		subtree: true,
		attributes: true,
		attributeFilter: ['inert'],
	});
}
