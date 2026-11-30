// The app's recordings from scripts/docs-images/images.toml, one per feature, which the home
// page's tabs show.
export type Recording = { src: string; poster: string; label: string };

export type Feature = {
	id: string;
	title: string;
	key?: string;
	recording: Recording;
};

export const features: Feature[] = [
	{
		id: 'apps',
		title: 'Apps',
		recording: {
			src: '/docs/images/home/apps-dark.mp4',
			poster: '/docs/images/home/apps-dark-poster.webp',
			label: 'Typing maps lists Maps first; ⌘K opens its actions.',
		},
	},
	{
		id: 'files',
		title: 'Files',
		recording: {
			src: '/docs/images/home/files-dark.mp4',
			poster: '/docs/images/home/files-dark-poster.webp',
			label:
				'With recent items on, the Reports folder is listed before you type; Tab browses into it and the arrows move through its files.',
		},
	},
	{
		id: 'in-files',
		title: 'In files',
		recording: {
			src: '/docs/images/home/in-files-dark.mp4',
			poster: '/docs/images/home/in-files-dark-poster.webp',
			label: 'Typing in and Space switches to searching inside files with Spotlight.',
		},
	},
	{
		id: 'dictionary',
		title: 'Dictionary',
		recording: {
			src: '/docs/images/home/dictionary-dark.mp4',
			poster: '/docs/images/home/dictionary-dark-poster.webp',
			label: 'd and Space looks up serendipity in the dictionary.',
		},
	},
	{
		id: 'keywords',
		title: 'Keywords',
		key: '?',
		recording: {
			src: '/docs/images/home/keywords-dark.mp4',
			poster: '/docs/images/home/keywords-dark-poster.webp',
			label: '? lists every command with its keyword.',
		},
	},
	{
		id: 'clipboard',
		title: 'Clipboard',
		recording: {
			src: '/docs/images/home/clipboard-dark.mp4',
			poster: '/docs/images/home/clipboard-dark-poster.webp',
			label: 'clip and Space lists the clipboard history, text and images, newest first.',
		},
	},
];
