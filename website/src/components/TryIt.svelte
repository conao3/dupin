<script lang="ts">
	import wallpaper from '../assets/wallpaper-dusk.webp';
	import { features } from '../recordings.ts';

	// Set once the tab is picked, so a visit that never picks it doesn't fetch the wallpaper.
	let { picked = false }: { picked?: boolean } = $props();
</script>

<!-- The launcher's own panel from dupin-panel, built for the browser and started by
     src/client/launcher-demo.ts when its tab is picked. The apps recording's poster stands in until
     it draws, and again if this browser can't. -->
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
	/* The panel floats over the landscape the recordings beside it are filmed over
	   (`nu scripts/docs-glass.nu wallpaper`), where they keep the glass, so switching
	   tabs only swaps what the panel shows. The wallpaper is opaque, so the recording just left
	   never shows through while this tab fades in. */
	.try {
		position: relative;
		height: 100%;
		margin: 0;
		/* Where the Apps recording beside it has the panel: 280 and 64 px into its 1488 px wide
		   poster. Padding percentages are of the width, so both sides keep to it at any size. */
		padding: 18.8% 4.3% 0;
		display: flex;
		flex-direction: column;
		gap: 12px;
		background: #1a1244 center / cover no-repeat;
		overflow: hidden;
	}

	/* Rune clears the canvas opaque around the panel's rounded corners, so the canvas is rounded
	   as the panel is, the 14 pt of the app's default corners. */
	/* Rune lays the panel out in CSS pixels, so it keeps its height on a narrow page; the room
	   for its tallest, the field over five rows (crates/dupin-web's ROWS), is kept so the
	   caption never moves or covers it. */
	.try-room {
		min-height: 337px;
	}

	.try-room canvas {
		border-radius: 14px;
	}

	/* The recording's poster, panel and wallpaper both, covers the whole frame until the panel
	   draws. */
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

	/* The panel keeps its field at the top as its list grows and shrinks, as the app's does; the
	   caption sits on the lake at the foot of the frame. */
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
