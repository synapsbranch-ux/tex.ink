import { expect, type Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, statSync } from 'node:fs';

// Shared steps for the browser tests.

export const someone = (prefix: string) => `${prefix}${Date.now().toString(36)}`;

export async function signIn(page: Page, user: string) {
	await page.goto('/projects');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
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

/** Runs `texink-cli` against the test database. */
export function cli(...cliArgs: string[]): string {
	const root = new URL('../../..', import.meta.url).pathname;
	const bin = process.env.E2E_CLI_BIN;
	const [cmd, args] = bin
		? [bin, [] as string[]]
		: ['cargo', ['run', '-q', '-p', 'texink-cli', '--']];
	return execFileSync(cmd, [...args, ...cliArgs], {
		cwd: root,
		encoding: 'utf8',
		env: {
			...process.env,
			TEXINK_CONFIG: '/nonexistent/texink.toml',
			TEXINK_DATABASE__URL:
				process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink',
			SQLX_OFFLINE: 'true'
		}
	});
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

export const fakeZotero = {
	base: 'http://127.0.0.1:4488',
	async reset() {
		await fetch(`${this.base}/_test/reset`, { method: 'POST' });
	},
	async edit(key: string, title: string) {
		await fetch(`${this.base}/_test/edit`, {
			method: 'POST',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify({ key, title })
		});
	}
};

/**
 * Calls a TexInk MCP tool the way an external AI client does: JSON-RPC
 * over Streamable HTTP with a personal access token. Returns the tool's
 * text and whether it reported an error.
 */
export async function mcpTool(
	request: import('@playwright/test').APIRequestContext,
	token: string,
	name: string,
	args: Record<string, unknown>
): Promise<{ text: string; isError: boolean }> {
	const headers = {
		authorization: `Bearer ${token}`,
		accept: 'application/json, text/event-stream',
		'mcp-protocol-version': '2025-06-18'
	};
	const response = await request.post('/mcp', {
		headers,
		data: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }
	});
	expect(response.status(), await response.text()).toBe(200);
	const body = await response.json();
	expect(body.error, JSON.stringify(body)).toBeUndefined();
	const text = (body.result.content as { type: string; text: string }[])
		.map((c) => c.text)
		.join('\n');
	return { text, isError: body.result.isError === true };
}

/** Creates a personal access token on the account page and returns it. */
export async function createToken(page: Page, name: string, access: 'read' | 'write') {
	await page.goto('/account/tokens');
	await page.getByLabel('Name').fill(name);
	await page.getByLabel('Access').selectOption(access);
	await page.getByRole('button', { name: 'Create token' }).click();
	const token = (await page.getByTestId('new-token').textContent())?.trim() ?? '';
	expect(token).toMatch(/^tink_/);
	return token;
}

/** Where the server writes emails in the browser tests (`mail.file_dir`). */
export const MAIL_DIR = '/tmp/texink-e2e-mail';

/** The subjects of the emails sent to `to`, newest first. */
export function emailSubjects(to: string): string[] {
	return readdirSync(MAIL_DIR)
		.map((name) => `${MAIL_DIR}/${name}`)
		.map((file) => ({ file, at: statSync(file).mtimeMs }))
		.sort((a, b) => b.at - a.at)
		.map(({ file }) => readFileSync(file, 'utf8'))
		.filter((text) => text.includes(`To: ${to}`))
		.map((text) => /^Subject: (.*)$/m.exec(text)?.[1]?.trim() ?? '');
}

/** The first link to `path` (such as `/invite/`) in the newest email to `to`. */
export function emailedLink(to: string, path: string): string {
	const messages = readdirSync(MAIL_DIR)
		.map((name) => `${MAIL_DIR}/${name}`)
		.map((file) => ({ file, at: statSync(file).mtimeMs }))
		.sort((a, b) => b.at - a.at)
		.map(({ file }) =>
			readFileSync(file, 'utf8')
				.replace(/=\r?\n/g, '')
				.replace(/=3D/g, '=')
		)
		.filter((text) => text.includes(`To: ${to}`));
	const match = messages[0]?.match(new RegExp(`https?://[^\\s"<>]+${path}[0-9a-f]{64}`));
	if (!match) throw new Error(`no email to ${to} with a ${path} link`);
	return match[0];
}

export const fakeStripe = 'http://127.0.0.1:4499';
/** The fake sign-in service, which also stands in for Zitadel and DNS. */
export const fakeOidc = 'http://127.0.0.1:4455';
export const fakeLulu = 'http://127.0.0.1:4500';

/** A US-letter document of a few dozen pages. */
export async function bookProject(page: Page, name: string) {
	await newProject(page, name);
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');
	await cursorOnLine(page, '\\begin{document}');
	await page.keyboard.insertText('\\usepackage[letterpaper]{geometry}\n');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'\\newcount\\pp \\loop Page \\the\\pp\\newpage\\advance\\pp by 1 \\ifnum\\pp<36\\repeat\n'
	);
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
}

/** Fills the delivery step. */
export async function fillAddress(page: Page) {
	const dialog = page.getByTestId('print-dialog');
	await dialog.getByLabel('Address', { exact: true }).fill('8 rue des Lilas');
	await dialog.getByLabel('City').fill('Lyon');
	await dialog.getByLabel('Postcode').fill('69003');
	await dialog.getByLabel('Country code').fill('fr');
	await dialog.getByLabel('Phone').fill('+33 4 72 00 00 00');
	await dialog.getByLabel('Phone').blur();
}
