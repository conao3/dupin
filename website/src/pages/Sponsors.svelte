<script lang="ts">
	import Footer from '../components/Footer.svelte';
	import Nav from '../components/Nav.svelte';
	import SponsorLogos from '../components/SponsorLogos.svelte';
	import { sponsorsImage, sponsorUrl } from '../site.ts';
</script>

<Nav />
<main class="sponsors">
	<header class="sponsors-head">
		<h1 class="display sponsors-title">Sponsors</h1>
		<p class="sponsors-sub">Dupin is free and open source. These sponsors keep it that way.</p>
	</header>

	<SponsorLogos width={320} />

	<a class="sponsor-wall" href={sponsorUrl}>
		<img src={sponsorsImage} alt="GitHub Sponsors" decoding="async" />
	</a>

	<section class="sponsors-how">
		<h2>Become a sponsor</h2>
		<p>Support Dupin through GitHub Sponsors.</p>
		<a class="btn-secondary" href={sponsorUrl}>
			<span class="btn-icon icon-[ph--heart]" aria-hidden="true"></span>
			Sponsor on GitHub
		</a>
	</section>
</main>
<Footer />

<style>
	.sponsors {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 56px;
		max-width: 960px;
		margin: 0 auto;
		padding: 72px 20px 112px;
		text-align: center;
	}

	.sponsors-head {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 16px;
	}

	.sponsors-title {
		margin: 0;
		font-size: clamp(32px, 5vw, 48px);
	}

	.sponsors-sub {
		margin: 0;
		font-size: clamp(16px, 1.4vw, 18px);
		color: var(--fg-muted);
		text-wrap: balance;
	}

	.sponsor-wall img {
		display: block;
		max-width: 100%;
		height: auto;
	}

	.sponsors-how {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 14px;
		padding-top: 40px;
		border-top: 1px solid var(--border);
		width: 100%;
	}

	.sponsors-how h2 {
		margin: 0;
		font-size: 22px;
		font-weight: 600;
		letter-spacing: -0.02em;
	}

	.sponsors-how p {
		margin: 0 0 8px;
		color: var(--fg-muted);
	}
</style>
