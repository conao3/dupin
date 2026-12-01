import { defineConfig, devices } from 'playwright/test';

export default defineConfig({
	testDir: './e2e',
	outputDir: '../target/website-e2e',
	workers: 2,
	use: {
		baseURL: 'http://127.0.0.1:4173',
		trace: 'retain-on-failure',
		screenshot: 'only-on-failure',
	},
	projects: [
		{ name: 'chromium', use: { browserName: 'chromium', viewport: { width: 1440, height: 900 } } },
		{ name: 'firefox', use: { browserName: 'firefox', viewport: { width: 1440, height: 900 } } },
		{ name: 'webkit', use: { browserName: 'webkit', viewport: { width: 1440, height: 900 } } },
		{ name: 'android', use: { ...devices['Pixel 7'], browserName: 'chromium' } },
		{ name: 'iphone', use: { ...devices['iPhone 15'], browserName: 'webkit' } },
	],
	webServer: {
		command: 'node e2e/server.ts',
		url: 'http://127.0.0.1:4173/docs/',
		reuseExistingServer: false,
	},
});
