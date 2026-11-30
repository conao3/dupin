<script lang="ts">
	// The page's own picture of the panel, shown until the demo draws and again if it can't.
	let { fallback = '' }: { fallback?: string } = $props();
</script>

<figure class="doc-launcher" data-launcher-demo="apps">
	<div class="doc-launcher-stage">
		<div data-demo-fallback>{@html fallback}</div>
		<div data-demo-panel hidden><canvas id="dupin-demo" aria-label="Dupin launcher demo"></canvas></div>
	</div>
	<figcaption>
		Tab into the panel or click its search field. Try typing <kbd>ma</kbd> to find Maps, or
		<kbd>?</kbd> to see the demo's keywords. Use <kbd>↑</kbd> and <kbd>↓</kbd> to select a result
		and <kbd>↩</kbd> to see what Dupin would open. The demo uses a sample app list.
	</figcaption>
</figure>
