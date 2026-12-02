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
