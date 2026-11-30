<script lang="ts">
	import { tick } from 'svelte';
	import type { Feature } from '../recordings.ts';
	import Clip from './Clip.svelte';

	// A feature's recording, in front of the page. It is a <dialog>, so Esc closes it and focus
	// returns to the button that opened it.
	let dialog = $state<HTMLDialogElement>();
	let open = $state<Feature>();

	// Opened once its title and Close button are in it, so its label is read and focus starts on
	// Close.
	export async function show(feature: Feature) {
		open = feature;
		await tick();
		dialog?.showModal();
	}

	const close = () => dialog?.close();
</script>

<dialog
	bind:this={dialog}
	class="recording"
	aria-label={open?.title}
	onclose={() => (open = undefined)}
	onclick={(event) => event.target === dialog && close()}
>
	{#if open}
		<div class="recording-body">
			<button type="button" class="recording-close" aria-label="Close" onclick={close}>×</button>
			<h2>{open.title}</h2>
			<Clip
				class="recording-clip"
				src={open.recording.src}
				poster={open.recording.poster}
				width={680}
				height={578}
				preload="auto"
				label={open.recording.label}
			/>
			<p>{open.recording.label}</p>
		</div>
	{/if}
</dialog>

<style>
	.recording {
		width: min(760px, calc(100vw - 32px));
		max-height: calc(100vh - 48px);
		padding: 0;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-lg);
		background: var(--bg-elev);
		color: var(--fg);
	}

	.recording[open] {
		animation: rise 0.22s var(--ease-out);
	}

	.recording::backdrop {
		background: rgba(0, 0, 0, 0.55);
		backdrop-filter: blur(14px);
	}

	.recording-body {
		position: relative;
		display: flex;
		flex-direction: column;
		gap: 12px;
		padding: 28px;
	}

	.recording-body h2 {
		margin: 0;
	}

	.recording-body p {
		margin: 0;
		color: var(--fg-muted);
	}

	.recording-body :global(.recording-clip) {
		width: 100%;
		height: auto;
		border-radius: var(--radius);
	}

	.recording-close {
		position: absolute;
		top: 16px;
		right: 16px;
		width: 32px;
		height: 32px;
		border: 0;
		border-radius: 50%;
		background: transparent;
		color: var(--fg-muted);
		font-size: 22px;
		cursor: pointer;
	}

	@keyframes rise {
		from {
			opacity: 0;
			transform: scale(0.96) translateY(8px);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.recording[open] {
			animation: none;
		}
	}
</style>
