import { expect, test, type Page } from '@playwright/test';

// The editor screen against the real server, collaboration socket and a real
// latexmk worker: editing, live sync between tabs, files, compiles, the log,
// SyncTeX in both directions and the editing tools.

const someone = (prefix: string) => `${prefix}${Date.now().toString(36)}`;

async function signIn(page: Page, user: string) {
	await page.goto('/projects');
	await page.getByRole('button', { name: 'Sign in' }).click();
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

const editor = (page: Page) => page.getByTestId('code-editor').locator('.cm-content');

/** The live text of the open document, read from CodeMirror. */
const source = (page: Page) =>
	page
		.getByTestId('code-editor')
		.locator('.cm-line')
		.allTextContents()
		.then((lines) => lines.join('\n'));

async function newProject(page: Page, name: string) {
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'Blank project' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill(name);
	await page.getByRole('button', { name: 'Create' }).click();
	await expect(page).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(editor(page)).toContainText('\\documentclass');
}

/** Puts the cursor at the start of the line that contains `text`. */
async function cursorOnLine(page: Page, text: string) {
	await editor(page).locator('.cm-line', { hasText: text }).first().click();
	await page.keyboard.press('Home');
}

test('write, sync, compile and jump between source and PDF', async ({ page, context }) => {
	test.setTimeout(120_000);
	const problems = watchConsole(page);
	const user = someone('cai');
	await signIn(page, user);
	await newProject(page, 'Paper');

	// Type a section with an outline entry.
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('\\section{Results}\nThe answer is 42.\n');
	await expect.poll(() => source(page)).toContain('The answer is 42.');
	await page.getByRole('tab', { name: 'Outline' }).click();
	await expect(page.getByTestId('outline').getByRole('button', { name: 'Results' })).toBeVisible();
	await page.getByRole('tab', { name: 'Files' }).click();

	// A second tab sees the text and edits flow both ways.
	// Sessions live in sessionStorage, so the second tab signs in on its own.
	const other = await context.newPage();
	const otherProblems = watchConsole(other);
	await signIn(other, user);
	await other.goto(page.url());
	await expect(editor(other)).toContainText('The answer is 42.');
	await cursorOnLine(other, 'The answer is 42.');
	await other.keyboard.type('% from the other tab\n');
	await expect.poll(() => source(page)).toContain('% from the other tab');
	await expect(page.getByTestId('peers').getByRole('button')).toHaveCount(1);

	// Edits survive a reload.
	await page.reload();
	await expect(editor(page)).toContainText('% from the other tab');
	await other.close();

	// Compile: the PDF appears.
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible();

	// Source → PDF: Ctrl+click a line highlights its place in the PDF.
	await editor(page)
		.locator('.cm-line', { hasText: 'The answer is 42.' })
		.click({
			modifiers: ['ControlOrMeta']
		});
	await expect(page.getByTestId('pdf-highlight').first()).toBeVisible();

	// PDF → source: double-click the highlighted text moves the cursor to its line.
	await cursorOnLine(page, '\\documentclass');
	const box = await page.getByTestId('pdf-highlight').first().boundingBox();
	if (!box) throw new Error('no highlight');
	await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
	await expect(page.getByTestId('code-editor').locator('.cm-activeLine')).toHaveText(
		'The answer is 42.'
	);

	// An error shows in the log and leads to its line.
	await cursorOnLine(page, 'The answer is 42.');
	await page.keyboard.type('\\undefinedcommand\n');
	await page.keyboard.press('ControlOrMeta+Enter');
	const entry = page
		.getByTestId('log-panel')
		.getByRole('button', { name: /Undefined control sequence/ });
	await expect(entry.first()).toBeVisible({ timeout: 60_000 });
	await cursorOnLine(page, '\\documentclass');
	await entry.first().click();
	await expect(page.getByTestId('code-editor').locator('.cm-activeLine')).toContainText(
		'\\undefinedcommand'
	);

	expect(problems).toEqual([]);
	expect(otherProblems).toEqual([]);
});

test('files, toolbar, visual mode, palette and tools', async ({ page }) => {
	test.setTimeout(150_000);
	const problems = watchConsole(page);
	await signIn(page, someone('dee'));
	await newProject(page, 'Notes');
	const tree = page.getByTestId('file-tree');

	// New file and folder, move by drag and drop, rename, delete.
	await page.getByRole('button', { name: 'New file' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('chapter.tex');
	await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
	await expect(tree.getByRole('treeitem', { name: /chapter\.tex/ })).toBeVisible();
	await tree.getByRole('treeitem', { name: /main\.tex/ }).click();
	await page.getByRole('button', { name: 'New folder' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('parts');
	await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
	const folder = tree.getByRole('treeitem', { name: /parts/ });
	await expect(folder).toBeVisible();
	await tree.getByRole('treeitem', { name: /chapter\.tex/ }).dragTo(folder);
	await expect(tree.getByRole('treeitem', { name: /chapter\.tex/ })).toHaveCSS(
		'padding-left',
		/2[0-9]\.?\d*px/
	);
	await tree.getByRole('button', { name: 'Actions for chapter.tex' }).click({ force: true });
	await page.getByRole('menuitem', { name: 'Rename' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('intro.tex');
	await page.getByRole('dialog').getByRole('button', { name: 'Rename' }).click();
	await expect(tree.getByRole('treeitem', { name: /intro\.tex/ })).toBeVisible();
	await expect(page.getByRole('dialog')).toBeHidden();
	await tree.getByRole('button', { name: 'Actions for intro.tex' }).click({ force: true });
	await page.getByRole('menuitem', { name: 'Delete' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
	await expect(tree.getByRole('treeitem', { name: /intro\.tex/ })).toBeHidden();

	// Toolbar: bold around a selection.
	await tree.getByRole('treeitem', { name: /main\.tex/ }).click();
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('word\n');
	await page.keyboard.press('ArrowUp');
	await page.keyboard.press('Shift+End');
	await page.getByRole('button', { name: 'Bold' }).click();
	await expect.poll(() => source(page)).toContain('\\textbf{word}');

	// Visual mode hides the markup.
	await page.getByRole('button', { name: 'Visual' }).click();
	await cursorOnLine(page, '\\documentclass');
	await expect(page.locator('.cm-visual-bold')).toHaveText('word');

	// The command palette runs screen commands.
	await page.keyboard.press('ControlOrMeta+Shift+P');
	await page.getByLabel('Command', { exact: true }).fill('outline');
	await page.keyboard.press('Enter');
	await expect(page.getByTestId('outline')).toBeVisible();
	await page.getByRole('button', { name: 'Code' }).click();

	// Table: inserted with booktabs, which the package manager then lists.
	await cursorOnLine(page, '\\end{document}');
	await page.getByRole('button', { name: 'Insert a table' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Insert' }).click();
	await expect.poll(() => source(page)).toContain('\\toprule');
	await expect.poll(() => source(page)).toContain('\\usepackage{booktabs}');
	await page.getByRole('button', { name: 'Packages' }).click();
	await expect(page.getByTestId('package-list')).toContainText('booktabs');

	// TeX Live search: describe what you need, add the package it suggests.
	await page.getByLabel('Package name').fill('commutative diagrams');
	const results = page.getByTestId('package-search');
	await expect(results).toContainText('tikz-cd');
	await results.getByRole('button', { name: 'Add tikz-cd' }).click();
	await expect.poll(() => source(page)).toContain('\\usepackage{tikz-cd}');
	await expect(results.getByRole('button', { name: 'tikz-cd loaded' })).toBeDisabled();
	await page
		.getByTestId('package-list')
		.getByRole('listitem')
		.filter({ hasText: 'tikz-cd' })
		.getByRole('button', { name: 'Remove' })
		.click();
	await expect.poll(() => source(page)).not.toContain('tikz-cd');

	// A misspelt package: the compile log names the right one and fixes it in one click.
	await page.getByLabel('Package name').fill('geometri');
	await page.getByRole('dialog').getByRole('button', { name: 'Add', exact: true }).click();
	await expect.poll(() => source(page)).toContain('\\usepackage{geometri}');
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	const hint = page.getByTestId('missing-file-hint').first();
	await expect(hint).toContainText('No TeX Live package provides geometri.sty', {
		timeout: 60_000
	});
	await hint.getByRole('button', { name: 'Use geometry' }).click();
	await expect.poll(() => source(page)).toContain('\\usepackage{geometry}');
	expect(await source(page)).not.toContain('geometri}');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });

	// \usepackage{ completes from the whole TeX Live catalog, not just a fixed list.
	await cursorOnLine(page, '\\usepackage{geometry}');
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowUp');
	await page.keyboard.type('\\usepackage{tikz-c');
	const completions = page.locator('.cm-tooltip-autocomplete');
	await expect(completions.getByRole('option', { name: /tikz-cd/ })).toBeVisible();
	await page.keyboard.press('Enter');
	await expect.poll(() => source(page)).toContain('\\usepackage{tikz-cd}\n\\usepackage{geometry}');

	// Markdown converts as you type.
	await page.getByRole('button', { name: 'Paste Markdown as LaTeX' }).click();
	await page.getByLabel('Markdown', { exact: true }).fill('## Plan\n- **one**');
	await expect(page.getByTestId('markdown-preview')).toContainText('\\subsection{Plan}');
	await page.getByRole('dialog').getByRole('button', { name: 'Insert' }).click();
	await expect.poll(() => source(page)).toContain('\\item \\textbf{one}');

	// Project search finds text in the live documents.
	await page.getByRole('tab', { name: 'Search' }).click();
	await page.getByLabel('Search in all files').fill('booktabs');
	await expect(page.getByTestId('search-panel').locator('mark').first()).toHaveText('booktabs');
	await page.getByRole('tab', { name: 'Files' }).click();

	// The formula editor loads MathLive under the strict CSP.
	await page.getByRole('button', { name: 'Formula editor' }).click();
	await expect(page.getByTestId('formula-field').locator('math-field')).toBeVisible();
	await page.keyboard.press('Escape');

	expect(problems).toEqual([]);
});
