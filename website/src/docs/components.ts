import type { Component } from 'svelte';
import { render } from 'svelte/server';
import AppearanceDemo from '../components/docs/AppearanceDemo.svelte';
import BackdropDemo from '../components/docs/BackdropDemo.svelte';
import DesignChoices from '../components/docs/DesignChoices.svelte';
import LatencyFigure from '../components/docs/LatencyFigure.svelte';
import LauncherLoop from '../components/docs/LauncherLoop.svelte';
import PanelHandoff from '../components/docs/PanelHandoff.svelte';
import Pipeline from '../components/docs/Pipeline.svelte';
import WaysIn from '../components/docs/WaysIn.svelte';

const components: Record<string, Component> = {
	AppearanceDemo,
	BackdropDemo,
	DesignChoices,
	LatencyFigure,
	LauncherLoop,
	PanelHandoff,
	Pipeline,
	WaysIn,
};

// A page in docs/ writes `<Name>` fallback `</Name>` for a component of the site. GitHub drops the
// unknown tag and shows the fallback; the site draws the component instead, handing it the
// fallback's HTML for a component that shows it until it can draw. The renderer leaves such a tag
// in its HTML as written, so this swaps it afterwards.
export function docComponents(html: string): string {
	return html.replace(
		/<([A-Z][A-Za-z]*)>([\s\S]*?)<\/\1>/g,
		(tag, name: string, fallback: string) => {
			const component = components[name];
			return component ? render(component, { props: { fallback } }).body : tag;
		},
	);
}
