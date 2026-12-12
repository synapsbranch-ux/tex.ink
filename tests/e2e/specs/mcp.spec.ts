import { expect, test } from '@playwright/test';

import {
	createToken,
	editor,
	grantPlan,
	mcpTool,
	newProject,
	signIn,
	someone,
	source,
	watchConsole
} from './helpers';

// An external AI client works on a project through MCP with a personal
// access token; its edits arrive in the editor as suggestions.

test('an AI tool connected over MCP suggests an edit that arrives in the editor', async ({
	page,
	request
}) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	const user = someone('mia');
	await signIn(page, user);
	grantPlan(user, 'pro');
	await newProject(page, 'Paper with AI help');
	const projectId = new URL(page.url()).pathname.split('/').pop() ?? '';
	const projectUrl = page.url();

	// The account page shows how to connect, with the new token filled in.
	const token = await createToken(page, 'Claude', 'write');
	const help = page.getByTestId('mcp-help');
	await expect(help.getByTestId('mcp-url')).toHaveText(/\/mcp$/);
	await expect(help.getByTestId('mcp-claude')).toContainText(`Authorization: Bearer ${token}`);

	// The AI tool reads the project and suggests an edit.
	const files = await mcpTool(request, token, 'list_files', { project_id: projectId });
	expect(files.text).toContain('main.tex');
	const read = await mcpTool(request, token, 'read_file', {
		project_id: projectId,
		path: 'main.tex'
	});
	expect(read.text).toContain('\\begin{document}');
	const suggested = await mcpTool(request, token, 'suggest_edit', {
		project_id: projectId,
		path: 'main.tex',
		old_text: '\\begin{document}',
		new_text: '\\begin{document}\nThis paragraph was suggested by an AI tool.'
	});
	expect(suggested.isError, suggested.text).toBe(false);

	// It shows up as an AI suggestion; the text changes only once accepted.
	await page.goto(projectUrl);
	await expect(editor(page)).toContainText('\\documentclass');
	await expect(page.getByTestId('review-count')).toHaveText('1');
	await expect(editor(page).locator('.cm-suggestion-insert')).toContainText(
		'suggested by an AI tool'
	);
	await page.getByRole('tab', { name: /Review/ }).click();
	const item = page.getByTestId('review-panel').getByTestId('suggestion');
	await expect(item).toHaveCount(1);
	await item.getByRole('button', { name: 'Accept' }).click();
	await expect(item).toHaveCount(0);
	await expect.poll(() => source(page)).toContain('This paragraph was suggested by an AI tool.');

	// A read-only token cannot suggest.
	const readOnly = await createToken(page, 'Reader', 'read');
	const refused = await mcpTool(request, readOnly, 'suggest_edit', {
		project_id: projectId,
		path: 'main.tex',
		old_text: 'This paragraph',
		new_text: 'That paragraph'
	});
	expect(refused.isError).toBe(true);
	expect(refused.text).toContain('read-only');
	expect(problems).toEqual([]);
});
