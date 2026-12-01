<!-- Settings → Appearance, drawn by crates/dupin-web-appearance on the canvas;
     src/client/appearance-demo.ts starts it. The screenshot shows until the page's first frame
     does, and stays where there is no JavaScript or no GPU. -->
<figure class="doc-appearance" data-appearance-demo>
	<div class="stage">
		<div class="frame">
			<img
				alt="Settings → Appearance: a theme preview with light, dark and system appearance, palette, font, width, rows and corners, then the backdrop and shaders folder."
				src="/docs/images/settings/appearance-dark.png"
				width="760"
				height="664"
			/>
			<canvas id="dupin-appearance" aria-label="Dupin's Appearance settings"></canvas>
		</div>
	</div>
	<figcaption>
		<span data-caption="still">Settings → Appearance in the app.</span>
		<span data-caption="live">
			This is the app's Appearance page, running in your browser on the Rust that draws it in Settings.
			Pick a palette, width, rows, corners or a backdrop and the preview follows; <kbd>Tab</kbd> moves between
			the controls and the arrow keys within one. Nothing is saved, the fonts are the two a browser build
			carries, and the preview is a stand-in for the panel, not the app's own.
		</span>
	</figcaption>
</figure>
