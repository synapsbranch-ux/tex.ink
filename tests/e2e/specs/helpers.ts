import { expect, type Page } from '@playwright/test';

// Shared steps for the browser tests.

export const someone = (prefix: string) => `${prefix}${Date.now().toString(36)}`;

export async function signIn(page: Page, user: string) {
	await page.goto('/projects');
	await page.getByRole('button', { name: 'Sign in' }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
}

export function watchConsole(page: Page): string[] {
	const problems: string[] = [];
	page.on('console', (msg) => {
		if (msg.type() === 'error') problems.push(`${msg.text()} at ${msg.location().url}`);
	});
	page.on('pageerror', (error) => problems.push(error.message));
	page.on('response', (response) => {
		if (response.status() >= 400) problems.push(`HTTP ${response.status()} ${response.url()}`);
	});
	return problems;
}

export const editor = (page: Page) => page.getByTestId('code-editor').locator('.cm-content');

/** The live text of the open document, read from CodeMirror. */
export const source = (page: Page) =>
	page
		.getByTestId('code-editor')
		.locator('.cm-line')
		.allTextContents()
		.then((lines) => lines.join('\n'));

export async function newProject(page: Page, name: string) {
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'Blank project' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill(name);
	await page.getByRole('button', { name: 'Create' }).click();
	await expect(page).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(editor(page)).toContainText('\\documentclass');
}

/** Puts the cursor at the start of the line that contains `text`. */
export async function cursorOnLine(page: Page, text: string) {
	await editor(page).locator('.cm-line', { hasText: text }).first().click();
	await page.keyboard.press('Home');
}

/** Runs a toolbar command, from the More menu when the pane is too narrow to show it. */
export async function tool(page: Page, name: string) {
	const toolbar = page.getByRole('toolbar', { name: 'Formatting' });
	const button = toolbar.getByRole('button', { name, exact: true });
	if (await button.isVisible()) return button.click();
	await toolbar.getByRole('button', { name: 'More tools' }).click();
	await page.getByRole('menuitem', { name }).click();
}

/** Switches between editing directly and suggesting changes. */
export async function editMode(page: Page, mode: 'Editing' | 'Suggesting') {
	await page.getByRole('button', { name: /^Editing mode/ }).click();
	await page.getByRole('menuitem', { name: new RegExp(`^${mode}`) }).click();
	await expect(page.getByRole('button', { name: `Editing mode: ${mode}` })).toBeVisible();
}
