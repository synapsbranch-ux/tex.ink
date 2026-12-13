import { expect, test, type Page } from '@playwright/test';

/** A user name nobody else in the database has. */
const someone = (prefix: string) => `${prefix}${Date.now().toString(36)}`;

async function signIn(page: Page, user: string) {
	await page.goto('/projects');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
}

function watchConsole(page: Page): string[] {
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

async function projectAction(page: Page, project: string, action: string) {
	// A menu or dialog that is still closing swallows the click.
	await expect(page.getByRole('menu')).toBeHidden();
	await expect(page.getByRole('dialog')).toBeHidden();
	await page.getByRole('button', { name: `Actions for ${project}` }).click();
	await page.getByRole('menuitem', { name: action }).click();
}

test('the app is served with a strict content security policy', async ({ request }) => {
	const response = await request.get('/projects');
	expect(response.status()).toBe(200);
	const policy = response.headers()['content-security-policy'] ?? '';
	expect(policy).toMatch(/script-src 'self' 'wasm-unsafe-eval' 'sha256-[A-Za-z0-9+/=]+'/);
	// WebAssembly for the spellchecker, but never eval.
	expect(policy).not.toMatch(/'unsafe-eval'/);
	expect(policy).toContain("frame-ancestors 'none'");
});

test('sign in and manage projects from the dashboard', async ({ page }) => {
	const problems = watchConsole(page);
	const user = someone('ada');
	await signIn(page, user);
	await expect(page.getByText('No projects yet')).toBeVisible();

	// Create a blank project; the editor opens next, then come back.
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'Blank project' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('Thesis');
	await page.getByRole('button', { name: 'Create' }).click();
	await expect(page).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(page.getByRole('heading', { name: 'Thesis' })).toBeVisible();
	await expect(page.getByTestId('file-tree').getByText('main.tex')).toBeVisible();
	await page.getByRole('button', { name: 'Project settings' }).click();
	await expect(page.getByLabel('Main document')).toHaveValue(/[0-9a-f-]{36}/);
	await page.getByLabel('Compiler').selectOption('lualatex');
	await expect(page.getByRole('dialog').getByRole('status')).toHaveText('Settings saved.');
	await page.reload();
	await page.getByRole('button', { name: 'Project settings' }).click();
	await expect(page.getByLabel('Compiler')).toHaveValue('lualatex');
	await page.keyboard.press('Escape');
	await page.getByRole('link', { name: 'Back to projects' }).click();
	await expect(page.getByRole('link', { name: 'Thesis' })).toBeVisible();
	await expect(page.getByRole('cell', { name: 'You' })).toBeVisible();

	// Rename and copy.
	await projectAction(page, 'Thesis', 'Rename');
	await page.getByRole('dialog').getByLabel('Name').fill('Thesis 2026');
	await page.getByRole('button', { name: 'Rename' }).click();
	await expect(page.getByRole('link', { name: 'Thesis 2026', exact: true })).toBeVisible();
	await projectAction(page, 'Thesis 2026', 'Make a copy');
	await page.getByRole('button', { name: 'Copy' }).click();
	await expect(page.getByRole('link', { name: 'Thesis 2026 (copy)' })).toBeVisible();

	// Search narrows the list.
	await page.getByLabel('Search projects by name').fill('copy');
	await expect(page.getByRole('link', { name: 'Thesis 2026', exact: true })).toBeHidden();
	await expect(page.getByRole('link', { name: 'Thesis 2026 (copy)' })).toBeVisible();
	await page.getByLabel('Search projects by name').fill('');
	await expect(page.getByRole('link', { name: 'Thesis 2026', exact: true })).toBeVisible();

	// Archive, then find it under Archived.
	await projectAction(page, 'Thesis 2026 (copy)', 'Archive');
	await page.getByRole('tab', { name: 'Archived' }).click();
	await expect(page).toHaveURL(/view=archived/);
	await expect(page.getByRole('link', { name: 'Thesis 2026 (copy)' })).toBeVisible();

	// Trash it, then delete it forever from the trash.
	await projectAction(page, 'Thesis 2026 (copy)', 'Move to trash');
	await page.getByRole('tab', { name: 'Trash' }).click();
	await expect(page.getByText('Thesis 2026 (copy)')).toBeVisible();
	await projectAction(page, 'Thesis 2026 (copy)', 'Delete forever');
	await page.getByRole('button', { name: 'Delete forever' }).click();
	await expect(page.getByText('The trash is empty.')).toBeVisible();

	// Download as zip.
	await page.getByRole('tab', { name: 'All' }).click();
	const download = page.waitForEvent('download');
	await projectAction(page, 'Thesis 2026', 'Download as zip');
	expect((await download).suggestedFilename()).toBe('Thesis 2026.zip');

	expect(problems).toEqual([]);
});

test('account pages: preferences, tokens, plan and deletion', async ({ page }) => {
	const problems = watchConsole(page);
	const user = someone('bea');
	await signIn(page, user);

	// Preferences persist and the appearance applies at once.
	await page.goto('/account/preferences');
	await page.getByLabel('Keyboard shortcuts').selectOption('vim');
	await page.getByLabel('Appearance').selectOption('dark');
	await page.getByRole('button', { name: 'Save preferences' }).click();
	await expect(page.getByText('Preferences saved.')).toBeVisible();
	await expect(page.locator('html')).toHaveClass(/dark/);
	await page.reload();
	await expect(page.getByLabel('Keyboard shortcuts')).toHaveValue('vim');

	// Plan and usage.
	await page.goto('/account/plan');
	await expect(page.getByText('Current plan')).toBeVisible();
	await expect(page.getByTestId('billing-status')).toHaveText('Free plan.');

	// A token is shown once, listed, then revoked.
	await page.goto('/account/tokens');
	await page.getByLabel('Name').fill('Laptop');
	await page.getByRole('button', { name: 'Create token' }).click();
	await expect(page.getByTestId('new-token')).toHaveText(/^tink_/);
	await expect(page.getByText('Laptop')).toBeVisible();
	await page.getByRole('button', { name: 'Revoke' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
	await expect(page.getByText('You have no tokens.')).toBeVisible();

	// Deleting the account needs the email, then signs out.
	await page.goto('/account/delete');
	const remove = page.getByRole('button', { name: 'Delete my account' });
	await expect(remove).toBeDisabled();
	await page.getByLabel(/Type your email/).fill(`${user}@example.com`);
	await remove.click();
	await expect(page.getByRole('heading', { name: 'Sign in to TexInk' })).toBeVisible();

	expect(problems).toEqual([]);
});
