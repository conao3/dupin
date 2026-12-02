<script lang="ts">
	import mark from '../../../assets/logo/dupin-mark.svg?raw';

	let { width = 34, height = 16 }: { width?: number; height?: number } = $props();

	const paths = mark.replace(/^[\s\S]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '');
	const glassesViewBox = '100 350 870 415';
</script>

<svg class="logo" viewBox={glassesViewBox} {width} {height} aria-hidden="true">{@html paths}</svg>

<style>
	.logo {
		color: var(--fg);
	}
</style>
