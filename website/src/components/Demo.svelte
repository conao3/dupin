<script lang="ts">
	import glass from '../../../docs/images/glass.json';
	import { features } from '../recordings.ts';
	import { startLauncherDemo } from '../client/launcher-demo.ts';
	import Clip from './Clip.svelte';
	import TryIt from './TryIt.svelte';

	// A tab per feature over Liquid Glass. Only the one shown is in the page, so the rest load when
	// picked.
	const tabs = features;

	// The tabs scripts/docs-glass.nu has recorded over real Liquid Glass; the others are headless
	// recordings over Flow.
	const captured: Record<string, unknown> = glass.clips;

	// Every tab's clip is in the page at once, stacked in one cell, so a switch never waits on a
	// request or a new element. The picked tab is `tab`; `shown` is the one on screen, which
	// follows it once its first frame can be drawn, so the clip before it stays up until then.
	let tab = $state('apps');
	let shown = $state('apps');
	let ready = $state<Record<string, boolean>>({});
	// Left until the page is idle, so the clips behind the first one load after it.
	let idle = $state(false);

	$effect(() => {
		const start = () => (idle = true);
		if ('requestIdleCallback' in window) {
			const handle = requestIdleCallback(start, { timeout: 3000 });
			return () => cancelIdleCallback(handle);
		}
		const handle = setTimeout(start, 1500);
		return () => clearTimeout(handle);
	});

	$effect(() => {
		if (ready[tab]) shown = tab;
	});

	const standIn = $derived(shown !== 'live' && !(`home/${shown}` in captured));

	// The first tab is the launcher itself, built for the browser, so it's seen before the
	// recordings; the page still opens on a recording, and the wasm loads only once the tab is
	// picked, so the page opens as light as the recordings make it.
	const ids = ['live', ...tabs.map((choice) => choice.id)];
	let live = $state<HTMLElement>();
	let started = false;

	const selectTab = (id: string) => {
		tab = id;
		if (id !== 'live') return;
		ready.live = true;
		if (!started && live) {
			started = true;
			startLauncherDemo(live);
		}
	};

	// Arrow keys, Home and End move between the tabs and pick the one they land on, as WAI-ARIA's
	// tabs do.
	const roving = (ids: string[], current: string, select: (id: string) => void) => (event: KeyboardEvent) => {
		const at = ids.indexOf(current);
		const next = {
			ArrowRight: at + 1,
			ArrowDown: at + 1,
			ArrowLeft: at - 1,
			ArrowUp: at - 1,
			Home: 0,
			End: ids.length - 1,
		}[event.key];
		if (next === undefined) return;
		event.preventDefault();
		const id = ids[(next + ids.length) % ids.length]!;
		select(id);
		const group = event.currentTarget as HTMLElement;
		group.querySelector<HTMLElement>(`[data-id="${id}"]`)?.focus();
	};
</script>

<div class="demo">
	<div class="picker">
		<div
			class="choices"
			role="tablist"
			aria-label="Features"
			tabindex="-1"
			onkeydown={roving(ids, tab, selectTab)}
		>
			<button
				type="button"
				role="tab"
				class="live-tab"
				id="demo-tab-live"
				data-id="live"
				aria-selected={tab === 'live'}
				aria-controls="demo-stage"
				tabindex={tab === 'live' ? 0 : -1}
				onclick={() => selectTab('live')}
			>
				Try it live
			</button>
			{#each tabs as choice (choice.id)}
				<button
					type="button"
					role="tab"
					id={`demo-tab-${choice.id}`}
					data-id={choice.id}
					aria-selected={tab === choice.id}
					aria-controls="demo-stage"
					tabindex={tab === choice.id ? 0 : -1}
					onclick={() => selectTab(choice.id)}
				>
					{choice.title}{#if choice.key}&nbsp;<kbd>{choice.key}</kbd>{/if}
				</button>
			{/each}
		</div>
		<a class="more" href="/docs/#features">More features →</a>
	</div>
	<div class="stage" id="demo-stage" role="tabpanel" aria-labelledby={`demo-tab-${tab}`}>
		{#each tabs as choice (choice.id)}
			<div class="slot" class:shown={shown === choice.id} inert={shown !== choice.id}>
				<Clip
					class="stage-clip"
					src={choice.recording.src}
					poster={choice.recording.poster}
					width={680}
					height={578}
					preload={shown === choice.id || tab === choice.id || idle ? 'auto' : 'metadata'}
					active={shown === choice.id}
					onready={() => (ready[choice.id] = true)}
					label={choice.recording.label}
				/>
			</div>
		{/each}
		<div class="slot" class:shown={shown === 'live'} inert={shown !== 'live'} bind:this={live}>
			<TryIt picked={ready.live} />
		</div>
	</div>
	<p class="note" aria-live="polite">
		{#if shown === 'live'}
			Not a recording: Dupin's own panel and search, running in your browser over a sample list of apps.
		{:else if standIn}
			This tab is a headless recording, not Liquid Glass.
		{/if}
		<a href="/docs/features/appearance/#backdrop">Add a shader behind the query field →</a>
	</p>
</div>

<style>
	.demo {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 16px;
		max-width: 680px;
		margin: 56px auto 0;
	}

	.picker {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		align-items: center;
		gap: 6px 12px;
	}

	.choices {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: 6px;
	}

	.choices button {
		padding: 5px 12px;
		border: 1px solid var(--border-strong);
		border-radius: 999px;
		background: transparent;
		color: var(--fg-muted);
		font: inherit;
		font-size: 13px;
		cursor: pointer;
		transition:
			background 150ms var(--ease-out),
			color 150ms var(--ease-out);
	}

	.choices button:hover {
		color: var(--fg);
		background: var(--bg-elev);
	}

	.choices button[aria-selected='true'],
	.choices button[aria-checked='true'] {
		color: var(--fg);
		background: var(--bg-card);
		border-color: var(--accent);
	}

	.choices button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}

	kbd {
		font: inherit;
		font-family: var(--font-mono);
		font-size: 0.92em;
	}

	.more {
		font-size: 13px;
		color: var(--fg-muted);
	}

	.more:hover {
		color: var(--fg);
	}

	.live-tab {
		color: var(--accent);
	}

	/* As tall as the tallest recording, so switching never moves the page. Every slot shares one
	   cell, so on a narrow page, where the live panel needs more room than the ratio gives, the
	   stage grows to hold it whichever tab shows. */
	.stage {
		position: relative;
		display: grid;
		width: 100%;
		aspect-ratio: 680 / 578;
	}

	.slot {
		position: relative;
		grid-area: 1 / 1;
		z-index: 1;
		opacity: 0;
		/* The clip leaving stays up, under the one arriving, until that has faded in. */
		transition: opacity 0s linear 0.25s;
	}

	.slot.shown {
		z-index: 2;
		opacity: 1;
		transition: opacity 0.25s ease;
	}

	@media (prefers-reduced-motion: reduce) {
		.slot,
		.slot.shown {
			transition: none;
		}
	}

	.stage :global(.stage-clip) {
		position: absolute;
		inset: 0;
	}

	.stage :global(.stage-clip video) {
		height: 100%;
		object-fit: contain;
		object-position: top;
	}

	.note {
		margin: 0;
		min-height: 3em;
		max-width: 60ch;
		font-size: 13px;
		line-height: 1.5;
		color: var(--fg-dim);
		text-align: center;
		text-wrap: balance;
	}

	.note a {
		color: var(--fg-muted);
		text-decoration: underline;
		text-underline-offset: 3px;
	}
</style>
