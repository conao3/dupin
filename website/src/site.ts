export const repo = 'https://github.com/dupinapp/dupin';
export const docsUrl = '/docs/';
export const releasesUrl = `${repo}/releases`;
export const sponsorUrl = 'https://github.com/sponsors/ryoppippi';
export const sponsorsImage = 'https://sponsors.ryoppippi.com/sponsors.png';
export const siteUrl = 'https://dupin.app';
export const siteName = 'Dupin';
export const tagline = 'type a keyword, reach anything';
export const siteDescription = 'The doorway to your Mac: type a keyword, reach anything.';

export const channels = {
	stable: {
		label: 'Stable',
		cask: 'x-ryoppippi/tap/dupin',
		dmg: `${repo}/releases/latest/download/Dupin.dmg`,
	},
	nightly: {
		label: 'Nightly',
		cask: 'x-ryoppippi/tap/dupin@nightly',
		dmg: `${repo}/releases/download/nightly/Dupin.dmg`,
		release: `${repo}/releases/tag/nightly`,
	},
} as const;

// Until the first stable release ships, every download link points at the nightly build.
export const stableReleased = false;
export const downloadChannel: keyof typeof channels = stableReleased ? 'stable' : 'nightly';

// macOS delivers a chord to only one app, so ⌘Space has to be freed before Dupin can take it.
export const freeHotkeySteps = [
	'System Settings → Keyboard → Keyboard Shortcuts… → Spotlight → untick "Show Spotlight search".',
	'Remove ⌘Space from any other launcher that holds it, such as Raycast or Alfred.',
] as const;

export const nixInstall = 'nix profile install github:dupinapp/dupin';

export const setupPrompt = `Install Dupin, a launcher for Apple silicon Macs, on this Mac and make ⌘Space open it.

1. Check that this is an Apple silicon Mac on macOS 14 or later.
2. Free ⌘Space: Spotlight's shortcut is under System Settings → Keyboard → Keyboard Shortcuts… → Spotlight → "Show Spotlight search". Also check whether Raycast, Alfred or another launcher holds ⌘Space. Tell me exactly what to untick if you cannot change it yourself.
3. Install it with Homebrew: \`brew install --cask ${channels.stable.cask}\`, then \`open -a Dupin\`. If that cask is not published yet, use \`brew install --cask ${channels.nightly.cask}\` instead. Without Homebrew, run \`${nixInstall}\` and \`open ~/.nix-profile/Applications/Dupin.app\`, asking me before installing Nix.
4. Ask me to press ⌘Space. If the panel does not show, read ~/Library/Logs/Dupin/dupin.log and tell me why.

Settings are described at https://dupin.app/docs/configuration/
`;
