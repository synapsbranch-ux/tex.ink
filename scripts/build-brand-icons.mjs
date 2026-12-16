#!/usr/bin/env node
// Builds the app icons from the logo sources in packages/ui/brand and copies
// them into every app's static folder. Run after changing the logo:
//   node scripts/build-brand-icons.mjs
// Needs Playwright's Chromium (PW_CHROMIUM_PATH to use another binary) and
// ImageMagick `convert` for favicon.ico.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const root = new URL('..', import.meta.url).pathname;
const brand = join(root, 'packages/ui/brand');
const apps = ['web', 'admin', 'landing'].map((a) => join(root, 'apps', a, 'static'));

const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const logo = readFileSync(join(brand, 'logo.svg'), 'utf8');
const browser = await chromium.launch(
	process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}
);
const page = await browser.newPage();

// size -> file; `square` drops the rounded corners for icons the platform
// masks itself (iOS home screen, Android adaptive icons).
const outputs = [
	{ size: 32, file: 'favicon-32.png' },
	{ size: 180, file: 'apple-touch-icon.png', square: true },
	{ size: 192, file: 'icon-192.png' },
	{ size: 512, file: 'icon-512.png' },
	{ size: 512, file: 'icon-maskable-512.png', square: true }
];
const work = join(tmpdir(), 'texink-brand');
mkdirSync(work, { recursive: true });

for (const { size, file, square = false } of outputs) {
	await page.setViewportSize({ width: size, height: size });
	let svg = logo.replace('<svg ', `<svg width="${size}" height="${size}" `);
	// The square variant also fills the 6px strip above and below the tile.
	if (square)
		svg = svg
			.replace('rx="84"', 'rx="0"')
			.replace(
				'viewBox="0 -6 1080 1080"',
				'viewBox="0 0 1080 1068" preserveAspectRatio="none"'
			);
	await page.setContent(`<html><body style="margin:0">${svg}</body></html>`);
	await page.screenshot({ path: join(work, file), omitBackground: !square });
}
await browser.close();

execFileSync('convert', [join(work, 'favicon-32.png'), join(work, 'favicon.ico')]);

const manifest = {
	name: 'TexInk',
	short_name: 'TexInk',
	icons: [
		{ src: '/icon-192.png', sizes: '192x192', type: 'image/png' },
		{ src: '/icon-512.png', sizes: '512x512', type: 'image/png' },
		{ src: '/icon-maskable-512.png', sizes: '512x512', type: 'image/png', purpose: 'maskable' }
	],
	theme_color: '#4346B9',
	background_color: '#FFFFFF',
	display: 'standalone'
};
writeFileSync(join(work, 'site.webmanifest'), JSON.stringify(manifest, null, '\t') + '\n');

for (const dir of apps) {
	copyFileSync(join(brand, 'logo.svg'), join(dir, 'favicon.svg'));
	copyFileSync(join(brand, 'logo-white.svg'), join(dir, 'logo-white.svg'));
	for (const f of [
		'favicon.ico',
		'apple-touch-icon.png',
		'icon-192.png',
		'icon-512.png',
		'icon-maskable-512.png',
		'site.webmanifest'
	]) {
		copyFileSync(join(work, f), join(dir, f));
	}
}
console.log(`icons written to ${apps.length} apps`);
