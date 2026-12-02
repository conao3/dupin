export function keepSidebarScroll() {
	const key = 'docs-sidebar-scroll';
	const sidebar = document.querySelector<HTMLElement>('.docs-sidebar');
	if (!sidebar) return;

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

	const tryStorage = <T>(use: () => T): T | undefined => {
		try {
			return use();
		} catch {
			return undefined;
		}
	};

	const sidebarScrolls = sidebar.scrollHeight > sidebar.clientHeight;
	if (sidebarScrolls) {
		const value = tryStorage(() => sessionStorage.getItem(key)) ?? null;
		const saved = value === null ? undefined : Number(value);
		const current = sidebar.querySelector<HTMLElement>('[aria-current="page"]');
		if (saved !== undefined && Number.isFinite(saved)) {
			sidebar.scrollTop = saved;
		} else if (current) {
			const box = sidebar.getBoundingClientRect();
			const link = current.getBoundingClientRect();
			sidebar.scrollTop += link.top - box.top - (box.height - link.height) / 2;
		}
	}

	const save = () => tryStorage(() => sessionStorage.setItem(key, String(sidebar.scrollTop)));
	sidebar.addEventListener('click', save);
	addEventListener('pagehide', save);
}
