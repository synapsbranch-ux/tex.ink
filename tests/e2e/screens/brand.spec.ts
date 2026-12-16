import { type ChildProcess, spawn } from 'node:child_process';

import { expect, type Page, test } from '@playwright/test';

import { cursorOnLine, newProject, signIn, someone } from '../specs/helpers';

// The main screens in light and dark, for before/after comparisons of the
// brand colours and logo. BRAND_TAG names the set (before, after, now).

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/brand`;
const tag = process.env.BRAND_TAG ?? 'now';
const root = new URL('../../..', import.meta.url).pathname;
const shot = (page: Page, name: string, fullPage = false) =>
	page.screenshot({ path: `${dir}/${tag}-${name}.png`, fullPage });

async function dark(page: Page, on: boolean) {
	await page.evaluate((on) => localStorage.setItem('mode-watcher-mode', on ? 'dark' : 'light'), on);
	await page.reload();
}

test('brand screens', async ({ page }) => {
	test.setTimeout(240_000);
	await page.setViewportSize({ width: 1440, height: 900 });

	await page.goto('/projects');
	await expect(page.getByRole('button', { name: 'Sign in', exact: true })).toBeVisible();
	await shot(page, '1-sign-in');

	await signIn(page, someone('sami'));
	await newProject(page, 'Wind power forecasting');
	await page.goto('/projects');
	await expect(page.getByRole('link', { name: /Wind power forecasting/ }).first()).toBeVisible();
	await shot(page, '2-projects');

	await page
		.getByRole('link', { name: /Wind power forecasting/ })
		.first()
		.click();
	const content = page.getByTestId('code-editor').locator('.cm-content');
	await expect(content).toHaveAttribute('aria-readonly', 'false');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'\\section{Introduction}\nWind power is one of the largest sources of electricity in Europe.\n'
	);
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await page.waitForTimeout(800);
	await shot(page, '3-editor');

	await dark(page, true);
	await expect(content).toHaveAttribute('aria-readonly', 'false');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await page.waitForTimeout(800);
	await shot(page, '4-editor-dark');

	await page.goto('/projects');
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await shot(page, '5-projects-dark');
	await dark(page, false);

	await page.goto('/account');
	await page.waitForTimeout(600);
	await shot(page, '6-account');

	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/projects');
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await shot(page, '7-phone-projects');
	await page.setViewportSize({ width: 1440, height: 900 });

	// Admin console.
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(someone('ops'));
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible();
	await page.waitForTimeout(800);
	await shot(page, '8-admin');

	// Landing site: the prerendered build, served as static files.
	const port = 4610;
	const server: ChildProcess = spawn(
		'python3',
		['-m', 'http.server', String(port), '-b', '127.0.0.1', '-d', `${root}apps/landing/build`],
		{ stdio: 'ignore' }
	);
	try {
		await expect
			.poll(async () => (await fetch(`http://127.0.0.1:${port}/`).catch(() => null))?.status, {
				timeout: 10_000
			})
			.toBe(200);
		await page.goto(`http://127.0.0.1:${port}/`);
		await page.waitForTimeout(800);
		await shot(page, '9-landing');
		await page.goto(`http://127.0.0.1:${port}/pricing.html`);
		await page.waitForTimeout(600);
		await shot(page, '10-pricing');
	} finally {
		server.kill();
	}
});
