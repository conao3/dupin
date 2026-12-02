<script lang="ts">
	import wallpaper from '../assets/wallpaper-dusk.webp';
	import { features } from '../recordings.ts';

	let { picked = false }: { picked?: boolean } = $props();
</script>

<figure class="try" data-launcher-demo="apps" data-deferred style:background-image={picked ? `url(${wallpaper})` : undefined}>
	<div class="try-still" data-demo-fallback>
		<img src={features[0]!.recording.poster} alt="The Dupin panel." />
	</div>
	<div class="try-room">
		<div data-demo-panel hidden>
			<canvas id="dupin-demo" aria-label="Dupin launcher demo"></canvas>
		</div>
	</div>
	<figcaption>
		Type <kbd>map</kbd> for Maps or <kbd>?</kbd> for keywords; <kbd>↑</kbd> <kbd>↓</kbd> move and
		<kbd>↩</kbd> shows what would open.
		<details>
			<summary>How does it run here?</summary>
			Dupin's own panel and search, written in Rust and compiled to WebAssembly, drawn on your GPU through
			WebGPU, with a plain card where the app has Liquid Glass.
		</details>
	</figcaption>
</figure>

<style>
	.try {
		position: relative;
		height: 100%;
		margin: 0;
		padding: 18.8% 4.3% 0;
		display: flex;
		flex-direction: column;
		gap: 12px;
		background: #1a1244 center / cover no-repeat;
		overflow: hidden;
	}

	.try-room {
		min-height: 337px;
	}

	.try-room canvas {
		border-radius: 14px;
	}

	.try-still:not([hidden]) {
		position: absolute;
		inset: 0;
	}

	.try-still img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
		object-position: top;
	}

	.try figcaption {
		position: relative;
		margin: auto -32px 0;
		padding: 28px 32px 16px;
		background: linear-gradient(transparent, rgba(10, 8, 30, 0.85));
		color: var(--fg-muted);
		font-size: 13px;
		line-height: 1.5;
	}

	.try summary {
		margin-top: 6px;
		cursor: pointer;
		color: var(--fg);
	}
</style>
