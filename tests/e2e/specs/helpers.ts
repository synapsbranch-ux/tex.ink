import { expect, type Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';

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

/** Grants a plan to a signed-in user's workspace with `texink-cli plans grant`. */
export function grantPlan(user: string, plan: string) {
	const root = new URL('../../..', import.meta.url).pathname;
	const bin = process.env.E2E_CLI_BIN;
	const [cmd, args] = bin
		? [bin, [] as string[]]
		: ['cargo', ['run', '-q', '-p', 'texink-cli', '--']];
	execFileSync(cmd, [...args, 'plans', 'grant', `${user}@example.com`, plan, '--reason', 'e2e'], {
		cwd: root,
		stdio: 'pipe',
		env: {
			...process.env,
			TEXINK_CONFIG: '/nonexistent/texink.toml',
			TEXINK_DATABASE__URL:
				process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink',
			SQLX_OFFLINE: 'true'
		}
	});
}

/** The fake GitHub's test helpers (see fake-github.mjs). */
export const fakeGitHub = {
	base: 'http://127.0.0.1:4477',
	async reset() {
		await fetch(`${this.base}/_test/reset`, { method: 'POST' });
	},
	async commit(files: Record<string, string | null>, message = 'Edit on GitHub') {
		const res = await fetch(`${this.base}/_test/commit`, {
			method: 'POST',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify({ files, message })
		});
		return (await res.json()) as { sha: string };
	},
	async files(): Promise<Record<string, string>> {
		return (await fetch(`${this.base}/_test/files`)).json();
	},
	async log(): Promise<
		{ sha: string; message: string; author: { name: string; email: string } }[]
	> {
		return (await fetch(`${this.base}/_test/log`)).json();
	}
};
