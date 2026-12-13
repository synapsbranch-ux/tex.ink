import { expect, test, type Page } from '@playwright/test';

import { cursorOnLine, editor, signIn, someone } from '../specs/helpers';

// Product shots for the landing site (apps/landing/static/shots). Written as
// PNG; scripts/landing-shots.sh converts them to WebP.

const dir = process.env.LANDING_SHOTS ?? 'screens-output/landing';
const shot = (page: Page, name: string) => page.screenshot({ path: `${dir}/${name}.png` });

async function fromTemplate(page: Page, slug: string, name: string) {
	await page.goto(`/projects?template=${slug}`);
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Project name').fill(name);
	await dialog.getByRole('button', { name: 'Create project' }).click();
	await expect(page).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');
}

async function compile(page: Page) {
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });
	await page.waitForTimeout(1500);
}

test('landing site shots', async ({ page }) => {
	test.setTimeout(240_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	await signIn(page, someone('ada'));

	// The editor next to its PDF.
	await fromTemplate(page, 'article', 'Wind power forecasting');
	await compile(page);
	await cursorOnLine(page, 'section{Method}');
	await shot(page, 'editor');

	// The agent fixes a compile error live.
	await cursorOnLine(page, 'section{Method}');
	await page.keyboard.press('Home');
	await page.keyboard.insertText('\\undefinedcommand\n');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Fix with AI' }).first()).toBeVisible({
		timeout: 60_000
	});
	await page.getByRole('button', { name: 'Assistant' }).click();
	const assistant = page.getByTestId('assistant');
	await assistant.getByLabel('Message to the assistant').fill('Fix the compile errors');
	await assistant.getByLabel('Message to the assistant').press('Enter');
	await expect(assistant.getByTestId('assistant-text').last()).toContainText('compiles now', {
		timeout: 90_000
	});
	const edit = assistant.getByTestId('assistant-step').filter({ hasText: 'Edited' });
	await edit.getByRole('button', { name: 'Show the change' }).click();
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });
	await expect(page.getByRole('button', { name: 'Fix with AI' })).toHaveCount(0);
	await page.waitForTimeout(1500);
	await shot(page, 'agent');
	await page.getByRole('button', { name: 'Close assistant' }).click();

	// A book, ready to print.
	await fromTemplate(page, 'book', 'The Valley of Winds');
	await compile(page);
	await shot(page, 'book');

	// The template gallery.
	await page.goto('/projects');
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'From a template' }).click();
	await expect(page.getByRole('dialog').getByTestId('template-card')).toHaveCount(9);
	await page.waitForTimeout(800);
	await shot(page, 'templates');
	await page.keyboard.press('Escape');

	// On a phone.
	await page.setViewportSize({ width: 390, height: 844 });
	await page.getByRole('link', { name: 'Wind power forecasting' }).first().click();
	await expect(page.getByTestId('code-editor')).toBeVisible();
	await page.getByRole('button', { name: 'PDF', exact: true }).click();
	await page.waitForTimeout(2000);
	await shot(page, 'phone');
});
