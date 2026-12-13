import { expect, test } from '@playwright/test';

import {
	cursorOnLine,
	editor,
	newProject,
	signIn,
	someone,
	editMode,
	fakeGitHub,
	grantPlan,
	createToken,
	mcpTool,
	tool,
	emailedLink
} from '../specs/helpers';

const dir = process.env.SCREENS_DIR ?? 'screens-output';
const shot = (page: import('@playwright/test').Page, name: string) =>
	page.screenshot({ path: `${dir}/${name}.png` });

test('product screenshots', async ({ page }) => {
	await signIn(page, someone('sami'));
	for (const name of ['Thesis draft', 'Lab report']) {
		await newProject(page, name);
		await page.goto('/projects');
	}
	await expect(page.getByText('Lab report')).toBeVisible();
	await shot(page, '01-dashboard');

	await page.getByText('Thesis draft').first().click();
	await expect(editor(page)).toContainText('\\documentclass');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'\\section{Results}\nWe study the equation $E = mc^2$ and its consequences.\n\n'
	);
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await page.waitForTimeout(1500);
	await shot(page, '02-editor-and-pdf');

	await tool(page, 'Packages');
	const dialog = page.getByRole('dialog');
	await dialog.getByRole('textbox').first().fill('tikz');
	await page.waitForTimeout(1200);
	await shot(page, '03-package-search');
	await page.keyboard.press('Escape');

	await page.getByRole('button', { name: 'AI', exact: true }).click();
	await expect(page.getByRole('menu')).toBeVisible();
	await page.waitForTimeout(400);
	await shot(page, '04-ai-menu');
	await page.keyboard.press('Escape');

	// A compile error with Explain / Fix with AI.
	await cursorOnLine(page, 'We study');
	await page.keyboard.insertText('\\undefinedcommand\n');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	const log = page.getByTestId('log-panel');
	await expect(log.getByRole('button', { name: 'Fix with AI' }).first()).toBeVisible({
		timeout: 60_000
	});
	await shot(page, '05-error-explain-fix');
	await log.getByRole('button', { name: 'Fix with AI' }).first().click();
	await expect(page.getByTestId('ai-dialog').getByRole('button', { name: 'Accept' })).toBeEnabled({
		timeout: 30_000
	});
	await page.waitForTimeout(600);
	await shot(page, '06-ai-fix-review');
	await page.getByTestId('ai-dialog').getByRole('button', { name: 'Discard' }).click();
	await cursorOnLine(page, '\\undefinedcommand');
	await page.keyboard.press('Shift+End');
	await page.keyboard.press('Delete');
	await page.keyboard.press('Delete');

	// Track changes.
	await editMode(page, 'Suggesting');
	await cursorOnLine(page, 'We study');
	await page.keyboard.press('End');
	await page.keyboard.type(' Its history is reviewed in Section 2.');
	await cursorOnLine(page, 'We study');
	for (let i = 0; i < 9; i++) await page.keyboard.press('Delete');
	await page.getByRole('tab', { name: /Review/ }).click();
	await page.waitForTimeout(500);
	await shot(page, '07-suggestions-review');

	// The assistant fixes an error live in the document, step by step.
	await page.getByTestId('review-panel').getByRole('button', { name: 'Reject all' }).click();
	await editMode(page, 'Editing');
	await cursorOnLine(page, 'We study');
	await page.keyboard.insertText('\\undefinedcommand\n');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(log.getByRole('button', { name: 'Fix with AI' }).first()).toBeVisible({
		timeout: 60_000
	});
	await page.getByRole('button', { name: 'Assistant' }).click();
	const assistant = page.getByTestId('assistant');
	await page.waitForTimeout(300);
	await shot(page, '08-assistant-empty');
	await cursorOnLine(page, 'We study');
	await page.keyboard.press('Shift+ArrowDown');
	await assistant.getByLabel('Message to the assistant').fill('Fix the compile errors');
	await assistant.getByLabel('Message to the assistant').press('Enter');
	await expect(assistant.getByTestId('assistant-text').last()).toContainText('compiles now', {
		timeout: 90_000
	});
	const edit = assistant.getByTestId('assistant-step').filter({ hasText: 'Edited' });
	await edit.getByRole('button', { name: 'Show the change' }).click();
	await page.waitForTimeout(500);
	await shot(page, '09-assistant-live-fix');
	await assistant.getByRole('button', { name: 'Mode: Agent' }).click();
	await page.waitForTimeout(300);
	await shot(page, '10-assistant-modes');
	await page.keyboard.press('Escape');
});

test('spellcheck screenshot', async ({ page }) => {
	await signIn(page, someone('sami'));
	await newProject(page, 'Spelled paper');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'This sentense explains the reserch. Math like $x = wrogn$ and \\label{sec:mispeled} is not checked.\n'
	);
	const errors = editor(page).locator('.cm-spell-error');
	await expect(errors).toHaveText(['sentense', 'reserch'], { timeout: 15_000 });
	await errors.first().click({ button: 'right' });
	await expect(page.getByRole('menu', { name: 'Spelling of sentense' })).toBeVisible();
	await page.waitForTimeout(300);
	await shot(page, '12-spellcheck');
});

test('comments screenshot', async ({ page }) => {
	await signIn(page, someone('sami'));
	await newProject(page, 'Commented paper');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'Our method improves accuracy by 12 percent on the benchmark.\nPrevious work did not report variance.\n'
	);
	await cursorOnLine(page, 'Our method improves');
	await page.keyboard.press('Shift+End');
	await page.getByRole('button', { name: 'Add comment' }).click();
	const box = page.getByTestId('comment-draft').getByLabel('New comment');
	await box.pressSequentially('Which benchmark? Please cite it, @');
	await page.keyboard.press('Enter');
	await page
		.getByTestId('comment-draft')
		.getByRole('button', { name: 'Comment', exact: true })
		.click();
	const thread = page.getByTestId('comment-thread');
	await thread.getByLabel('Reply').fill('ImageNet. I added the citation.');
	await thread.getByRole('button', { name: 'Reply', exact: true }).click();
	await expect(thread.getByTestId('comment')).toHaveCount(2);
	await cursorOnLine(page, 'Previous work');
	await page.waitForTimeout(400);
	await shot(page, '11-comments');
});

test('history screenshot', async ({ page }) => {
	await signIn(page, someone('sami'));
	await newProject(page, 'Thesis draft');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('\\section{Method}\nWe measure the error on three datasets.\n\n');
	await page.getByRole('tab', { name: 'History' }).click();
	const panel = page.getByTestId('history-panel');
	await panel.getByRole('button', { name: 'Label the current version' }).click();
	await panel.getByLabel('Version label').fill('Sent to supervisor');
	await panel.getByRole('button', { name: 'Save' }).click();
	await expect(panel.getByTestId('history-version').first()).toContainText('Sent to supervisor');
	await cursorOnLine(page, 'We measure');
	await page.keyboard.press('End');
	await page.keyboard.insertText(' Results improve by 12 percent.');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('\\section{Conclusion}\nThe method works.\n\n');
	await panel.getByTestId('history-version').first().click();
	const view = page.getByTestId('history-view');
	await view.getByRole('button', { name: 'Vs. now' }).click();
	await expect(view.getByTestId('history-diff')).toContainText('Conclusion');
	await page.waitForTimeout(400);
	await shot(page, '13-history');
});

test('github screenshots', async ({ page }) => {
	await fakeGitHub.reset();
	const user = someone('sami');
	await signIn(page, user);
	grantPlan(user, 'pro');
	await newProject(page, 'Thesis draft');
	await page.getByRole('tab', { name: 'GitHub' }).click();
	const panel = page.getByTestId('git-panel');
	await panel.getByRole('button', { name: 'Connect GitHub' }).click();
	await panel.getByLabel('Repository').selectOption({ label: 'octo-writer/thesis' });
	await expect(panel.getByLabel('Branch')).toHaveValue('main');
	await page.waitForTimeout(300);
	await shot(page, '14-github-link');
	await panel.getByRole('button', { name: 'Link repository' }).click();
	await expect(panel.getByTestId('git-incoming')).toBeVisible();
	await page.waitForTimeout(300);
	await shot(page, '15-github-changes');
	await panel.getByRole('button', { name: 'Pull 2 from GitHub' }).click();
	await expect(panel.getByTestId('git-notice')).toBeVisible();
	await panel.getByLabel('Commit message').fill('Start the thesis in TexInk');
	await panel.getByRole('button', { name: /^Push \d+ change/ }).click();
	await expect(panel).toContainText('The project and the branch are the same.');

	const remote = (await fakeGitHub.files())['main.tex'].replace(
		'\\end{document}',
		'A co-author wrote this on GitHub.\n\\end{document}'
	);
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('I wrote this in TexInk.\n');
	await fakeGitHub.commit(
		{ 'main.tex': remote, 'refs.bib': '@book{knuth84,\n  title = {The TeXbook}\n}\n' },
		'Add references'
	);
	const conflicts = panel.getByTestId('git-conflicts');
	await expect(conflicts).toContainText('main.tex', { timeout: 15_000 });
	await conflicts.getByTestId('git-change').click();
	await expect(panel.getByTestId('git-diff')).toContainText('co-author');
	await conflicts.getByRole('radio', { name: 'Keep mine' }).click();
	await page.waitForTimeout(400);
	await shot(page, '16-github-conflict');

	await page.goto('/account/integrations');
	await expect(page.getByTestId('github-integration')).toContainText('octo-writer');
	await shot(page, '17-github-account');
});

test('mcp screenshots', async ({ page, request }) => {
	const user = someone('sami');
	await signIn(page, user);
	grantPlan(user, 'pro');
	await newProject(page, 'Thesis draft');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'\\section{Results}\nOur model reach 91 percent accuracy on the test set.\n\n'
	);
	await page.waitForTimeout(800);
	const projectId = new URL(page.url()).pathname.split('/').pop() ?? '';
	const projectUrl = page.url();
	const token = await createToken(page, 'Claude Code', 'write');
	await page.getByTestId('mcp-help').scrollIntoViewIfNeeded();
	await page.waitForTimeout(300);
	await shot(page, '18-mcp-connect');
	const edit = await mcpTool(request, token, 'suggest_edit', {
		project_id: projectId,
		path: 'main.tex',
		old_text: 'Our model reach 91 percent',
		new_text: 'Our model reaches 91%'
	});
	expect(edit.isError, edit.text).toBe(false);
	await mcpTool(request, token, 'add_comment', {
		project_id: projectId,
		path: 'main.tex',
		quote: 'test set',
		body: 'Which test set? Name it and cite its source.'
	});
	await page.goto(projectUrl);
	await expect(page.getByTestId('review-count')).toHaveText('2');
	await page.getByRole('tab', { name: /Review/ }).click();
	await expect(page.getByTestId('review-panel').getByTestId('suggestion')).toHaveCount(1);
	await cursorOnLine(page, 'Our model');
	await page.waitForTimeout(500);
	await shot(page, '19-mcp-suggestion');
});

test('figure and image screenshots', async ({ page }) => {
	await signIn(page, someone('sami'));
	await newProject(page, 'Thesis draft');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('\\section{Results}\nOur method improves accuracy.\n\n');
	const menu = page.getByRole('button', { name: 'AI', exact: true });
	await menu.click();
	await page.getByRole('menuitem', { name: 'Draw a figure…' }).click();
	const dialog = page.getByTestId('figure-dialog');
	await dialog
		.getByLabel('Describe the figure')
		.fill('A bar chart of accuracy: baseline 71, ours 84, ours with augmentation 91.');
	await dialog.getByRole('button', { name: 'Draw' }).click();
	await expect(dialog.getByTestId('figure-preview')).toBeVisible({ timeout: 90_000 });
	await page.waitForTimeout(800);
	await shot(page, '20-figure-preview');
	await dialog.getByRole('button', { name: 'Insert' }).click();
	await expect(dialog).toBeHidden();
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('log-panel')).toContainText(/Errors\s*0/, { timeout: 60_000 });
	await cursorOnLine(page, '\\caption{A bar chart');
	await page.waitForTimeout(1500);
	await shot(page, '21-figure-in-pdf');

	await cursorOnLine(page, '\\end{document}');
	await menu.click();
	await page.getByRole('menuitem', { name: 'Generate an image…' }).click();
	await dialog.getByLabel('Describe the image').fill('A lighthouse at dawn over a calm sea');
	await dialog.getByRole('button', { name: 'Generate' }).click();
	await expect(dialog.getByTestId('image-preview')).toBeVisible({ timeout: 30_000 });
	await page.waitForTimeout(500);
	await shot(page, '22-image');
	await dialog.getByRole('button', { name: 'Cancel' }).click();

	await page.getByRole('button', { name: 'Assistant' }).click();
	const box = page.getByTestId('assistant').getByLabel('Message to the assistant');
	await box.click();
	await box.pressSequentially('Check the citations in @ma');
	await expect(page.getByTestId('mention-list')).toBeVisible();
	await page.waitForTimeout(300);
	await shot(page, '23-assistant-mention');
});

test('sharing screenshots', async ({ page, browser }) => {
	test.setTimeout(120_000);
	const owner = someone('sami');
	const nora = someone('nora');
	const omar = someone('omar');
	await signIn(page, owner);
	grantPlan(owner, 'pro');
	await newProject(page, 'Thesis draft');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });

	// Nora joins from her email; Omar's invitation waits on his dashboard.
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const dialog = page.getByTestId('share-dialog');
	await dialog.getByTestId('invite-email').fill(`${nora}@example.com`);
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByTestId('invitation-row')).toHaveCount(1);
	const guest = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const noraPage = await guest.newPage();
	await noraPage.goto(emailedLink(`${nora}@example.com`, '/invite/'));
	await expect(noraPage.getByTestId('join-card').getByRole('heading')).toContainText('invited you');
	await noraPage.screenshot({ path: `${dir}/25-invitation.png` });
	await noraPage.getByRole('button', { name: 'Sign in', exact: true }).click();
	await noraPage.getByLabel('User').fill(nora);
	await noraPage.getByRole('button', { name: 'Continue' }).click();
	await noraPage.getByTestId('join-button').click();
	await expect(editor(noraPage)).toContainText('\\documentclass');
	await dialog.getByTestId('invite-email').fill(`${omar}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('reviewer');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByTestId('invitation-row')).toHaveCount(1);
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	await expect(dialog.getByTestId('member-row')).toHaveCount(2);
	await page.waitForTimeout(400);
	await shot(page, '24-share-people');

	await dialog.getByRole('tab', { name: 'Links' }).click();
	await dialog.getByTestId('link-public').getByRole('switch').click();
	await dialog.getByTestId('link-edit').getByRole('switch').click();
	await expect(dialog.getByTestId('link-url-edit')).toBeVisible();
	const url = await dialog.getByTestId('link-url-public').inputValue();
	await shot(page, '26-share-links');
	await dialog.getByRole('tab', { name: 'Activity' }).click();
	await expect(dialog.getByTestId('sharing-activity')).toBeVisible();
	await shot(page, '27-share-activity');

	const anonymous = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const viewer = await anonymous.newPage();
	await viewer.goto(url);
	await expect(viewer.getByTestId('public-source')).toContainText('\\documentclass');
	await viewer.waitForTimeout(1500);
	await viewer.screenshot({ path: `${dir}/28-public-page.png` });

	const omarContext = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const omarPage = await omarContext.newPage();
	await signIn(omarPage, omar);
	await expect(omarPage.getByTestId('invitations')).toBeVisible();
	await omarPage.screenshot({ path: `${dir}/29-dashboard-invitation.png` });
	await Promise.all([guest.close(), anonymous.close(), omarContext.close()]);
});

test('own AI key screenshots', async ({ page }) => {
	await signIn(page, someone('kai'));
	await page.goto('/account/ai');
	const card = page.getByTestId('ai-key');
	await expect(card.getByLabel('OpenRouter key')).toBeVisible();
	await shot(page, '30-ai-key-empty');
	await card.getByLabel('OpenRouter key').fill('sk-or-v1-e2e0123456789abcdef0123456789ab7c1d');
	await card.getByRole('button', { name: 'Check and save' }).click();
	await expect(card.getByTestId('ai-key-hint')).toHaveText('…7c1d');
	await shot(page, '31-ai-key-saved');
	await page.goto('/projects');
	await newProject(page, 'Own key paper');
	await page.getByRole('button', { name: 'AI', exact: true }).click();
	await expect(page.getByRole('menu')).toContainText('Paid with your OpenRouter key');
	await page.waitForTimeout(400);
	await shot(page, '32-ai-menu-own-key');
});
