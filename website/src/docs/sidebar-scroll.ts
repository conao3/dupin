// Docs pages are separate documents, so the sidebar would reopen scrolled to the top on every
// link. This runs inline after the body, before first paint, hence it must not import anything:
// the host inlines it with `toString()`.
export function keepSidebarScroll() {
	const key = 'docs-sidebar-scroll';
	const sidebar = document.querySelector<HTMLElement>('.docs-sidebar');
	if (!sidebar) return;

	// Translated navigation can occupy more than one line. Keep the sticky sidebar and anchor
	// targets below the header as its text, fonts or viewport change.
	const header = document.querySelector<HTMLElement>('.nav');
	if (header) {
		const measure = () => {
			document.documentElement.style.setProperty(
				'--docs-header-height',
				`${header.getBoundingClientRect().height}px`,
			);
		};
		measure();
		new ResizeObserver(measure).observe(header);
	}

	// Open on desktop and collapse on mobile using the native details state, rather than a CSS
	// override of closed content. Without scripts the server's open list stays usable too.
	const toc = sidebar.querySelector<HTMLDetailsElement>('.docs-toc');
	const narrow = matchMedia('(max-width: 820px)');
	const resize = () => {
		if (!toc) return;
		toc.open = !narrow.matches;
		if (!toc.open && toc.contains(document.activeElement)) {
			toc.querySelector('summary')?.focus();
		} else if (toc.open && document.activeElement === toc.querySelector('summary')) {
			toc.querySelector<HTMLElement>('[aria-current="page"]')?.focus();
		}
	};
	resize();
	narrow.addEventListener('change', resize);

	// Below 820px the list is a collapsed `<details>` and the page scrolls, not the sidebar.
	if (sidebar.scrollHeight > sidebar.clientHeight) {
		let saved: number | undefined;
		try {
			const value = sessionStorage.getItem(key);
			if (value !== null) saved = Number(value);
		} catch {
			// Storage can be blocked; fall back to the current page's link.
		}
		const current = sidebar.querySelector<HTMLElement>('[aria-current="page"]');
		if (saved !== undefined && Number.isFinite(saved)) {
			sidebar.scrollTop = saved;
		} else if (current) {
			const box = sidebar.getBoundingClientRect();
			const link = current.getBoundingClientRect();
			sidebar.scrollTop += link.top - box.top - (box.height - link.height) / 2;
		}
	}

	const save = () => {
		try {
			sessionStorage.setItem(key, String(sidebar.scrollTop));
		} catch {
			// Nothing to do: the next page scrolls to its own link.
		}
	};
	sidebar.addEventListener('click', save);
	addEventListener('pagehide', save);
}
