import type { Component } from 'svelte';
import Download from './Download.svelte';
import Home from './Home.svelte';
import Sponsors from './Sponsors.svelte';

export type PageProps = {
	home: Record<string, never>;
	download: Record<string, never>;
	sponsors: Record<string, never>;
};
export type PageName = keyof PageProps;

export const pages = { home: Home, download: Download, sponsors: Sponsors } satisfies {
	[Name in PageName]: Component<PageProps[Name]>;
};
