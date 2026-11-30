<script lang="ts">
	import { sponsors } from '../sponsors.ts';

	let { width }: { width: number } = $props();
</script>

<ul class="sponsor-logos" style:--logo-width="{width}px">
	{#each sponsors as sponsor (sponsor.name)}
		<li>
			<a href={sponsor.href}>
				<img src={sponsor.logo} alt={sponsor.name} {width} decoding="async" />
			</a>
		</li>
	{/each}
</ul>

<style>
	.sponsor-logos {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: center;
		gap: 24px 48px;
		margin: 0;
		padding: 0;
		list-style: none;
	}

	img {
		display: block;
		width: min(var(--logo-width), 70vw);
		height: auto;
		opacity: 0.8;
		transition: opacity 0.18s ease;
	}

	a:hover img {
		opacity: 1;
	}
</style>
