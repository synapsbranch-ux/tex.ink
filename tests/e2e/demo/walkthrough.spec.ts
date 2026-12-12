import { expect, test, type Page } from '@playwright/test';

// A narrated tour of TexInk for the product video. Each step shows a caption,
// then does what it says in the real app (real server, real compiles).

async function caption(page: Page, text: string, hold = 1600) {
	await page.evaluate((t) => {
		let el = document.getElementById('demo-caption');
		if (!el) {
			el = document.createElement('div');
			el.id = 'demo-caption';
			el.style.cssText =
				'position:fixed;left:50%;bottom:28px;transform:translateX(-50%);z-index:99999;' +
				'background:rgba(17,24,39,.92);color:#fff;font:600 20px/1.4 system-ui,sans-serif;' +
				'padding:12px 22px;border-radius:12px;box-shadow:0 8px 30px rgba(0,0,0,.35);' +
				'max-width:80vw;text-align:center;pointer-events:none';
			document.body.append(el);
		}
		el.textContent = t;
	}, text);
	await page.waitForTimeout(hold);
}

const editor = (page: Page) => page.getByTestId('code-editor').locator('.cm-content');

async function lineStart(page: Page, text: string) {
	await editor(page).locator('.cm-line', { hasText: text }).first().click();
	await page.keyboard.press('Home');
}

async function type(page: Page, text: string) {
	await page.keyboard.type(text, { delay: 35 });
}

test('TexInk walkthrough', async ({ page, context }) => {
	const user = `sami${Date.now().toString(36)}`;

	// --- Sign in and dashboard ---
	await page.goto('/projects');
	await caption(page, 'TexInk: write LaTeX together, compile in a safe sandbox');
	await page.getByRole('button', { name: 'Sign in' }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await caption(page, 'Sign in, then the dashboard lists your projects');

	await page.getByRole('button', { name: 'New project' }).click();
	await caption(page, 'Start a blank project, or import a zip', 1200);
	await page.getByRole('menuitem', { name: 'Blank project' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('My Thesis');
	await page.getByRole('button', { name: 'Create' }).click();
	await expect(editor(page)).toContainText('\\documentclass');
	await caption(
		page,
		'The editor: files on the left, source in the middle, PDF on the right',
		2400
	);

	// --- Writing with completion ---
	await lineStart(page, '\\end{document}');
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowUp');
	await caption(page, 'Autocompletion knows LaTeX commands and environments', 900);
	await type(page, '\\subsec');
	await page.waitForTimeout(700);
	await page.keyboard.press('Enter');
	await type(page, 'Results');
	await page.keyboard.press('End');
	await page.keyboard.press('Enter');
	await type(page, 'Energy and mass are linked by \\(E = mc^2\\). This matters.\n');

	// --- Toolbar ---
	await caption(page, 'Toolbar and shortcuts: select a word and make it bold', 900);
	await editor(page).locator('.cm-line', { hasText: 'This matters.' }).click();
	await page.keyboard.press('End');
	await page.keyboard.press('ArrowLeft');
	for (let i = 0; i < 7; i++) await page.keyboard.press('Shift+ArrowLeft');
	await page.getByRole('button', { name: 'Bold' }).click();
	await page.waitForTimeout(800);

	// --- Table and formula tools ---
	await lineStart(page, '\\end{document}');
	await caption(page, 'Insert a table without writing tabular by hand', 900);
	await page.getByRole('button', { name: 'Insert a table' }).click();
	await page.waitForTimeout(900);
	await page.getByRole('dialog').getByPlaceholder('Caption').fill('Measurements');
	await page.waitForTimeout(500);
	await page.getByRole('dialog').getByRole('button', { name: 'Insert' }).click();
	await page.waitForTimeout(900);
	await caption(page, 'The needed package (booktabs) was added to the preamble for you', 1800);

	await lineStart(page, '\\end{document}');
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowUp');
	await type(page, 'A formula: ');
	await caption(page, 'The formula editor: type math visually', 900);
	await page.getByRole('button', { name: 'Formula editor' }).click();
	await page.waitForTimeout(1200);
	await type(page, 'x^2');
	await page.keyboard.press('ArrowRight');
	await type(page, '+1');
	await page.waitForTimeout(800);
	await page.getByRole('dialog').getByRole('button', { name: 'Insert' }).click();
	await page.waitForTimeout(600);

	// --- Visual mode ---
	await caption(page, 'Visual mode hides the markup and shows typeset formulas', 600);
	await page.getByRole('button', { name: 'Visual' }).click();
	await lineStart(page, '\\documentclass');
	await page.waitForTimeout(2200);
	await page.getByRole('button', { name: 'Code' }).click();

	// --- Compile and PDF ---
	await caption(page, 'Compile: the document builds in an isolated sandbox', 600);
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible();
	await caption(page, 'The PDF appears next to the source', 2000);

	// --- SyncTeX ---
	await caption(page, 'Ctrl+click a line: TexInk shows where it is in the PDF', 900);
	await editor(page)
		.locator('.cm-line', { hasText: 'Energy and mass' })
		.click({ modifiers: ['ControlOrMeta'] });
	await expect(page.getByTestId('pdf-highlight').first()).toBeVisible();
	await page.waitForTimeout(1500);
	await lineStart(page, '\\documentclass');
	await caption(page, 'Double-click the PDF: the editor jumps to the source line', 900);
	const box = await page.getByTestId('pdf-highlight').first().boundingBox();
	if (box) await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
	await page.waitForTimeout(1600);

	// --- Errors in the log ---
	await lineStart(page, 'Energy and mass');
	await type(page, '\\typo\n');
	await caption(page, 'Mistakes show in the log; click one to go to its line', 600);
	await page.keyboard.press('ControlOrMeta+Enter');
	const entry = page
		.getByTestId('log-panel')
		.getByRole('button', { name: /Undefined control sequence/ })
		.first();
	await expect(entry).toBeVisible({ timeout: 60_000 });
	await page.waitForTimeout(1000);
	await lineStart(page, '\\documentclass');
	await entry.click();
	await page.waitForTimeout(1400);

	// --- Live collaboration ---
	await caption(page, 'Live collaboration: a co-author types in another window…', 600);
	const other = await context.newPage();
	await other.goto('/projects');
	await other.getByRole('button', { name: 'Sign in' }).click();
	await other.getByLabel('User').fill(user);
	await other.getByRole('button', { name: 'Continue' }).click();
	await other.goto(page.url());
	await expect(other.getByTestId('code-editor').locator('.cm-content')).toContainText('Results');
	await other
		.getByTestId('code-editor')
		.locator('.cm-line', { hasText: '\\end{document}' })
		.click();
	await other.keyboard.press('Home');
	await page.bringToFront();
	await other.keyboard.type('Written live by a co-author.\n', { delay: 60 });
	await caption(page, '…and the text appears here instantly, with their avatar at the top', 2200);
	await other.close();

	// --- Files ---
	await caption(page, 'Files: create, rename, drag into folders, upload', 600);
	await page.getByRole('button', { name: 'New folder' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('chapters');
	await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
	await page
		.getByTestId('file-tree')
		.getByRole('treeitem', { name: /main\.tex/ })
		.click();
	await page.getByRole('button', { name: 'New file' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill('intro.tex');
	await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
	await page.waitForTimeout(600);
	const tree = page.getByTestId('file-tree');
	await tree
		.getByRole('treeitem', { name: /intro\.tex/ })
		.dragTo(tree.getByRole('treeitem', { name: /chapters/ }));
	await page.waitForTimeout(1200);

	// --- Outline, search, palette ---
	await tree.getByRole('treeitem', { name: /main\.tex/ }).click();
	await page.getByRole('tab', { name: 'Outline' }).click();
	await caption(page, 'The outline lists the sections of the open file', 1600);
	await page.getByRole('tab', { name: 'Search' }).click();
	await page.getByLabel('Search in all files').fill('mass');
	await caption(page, 'Search across every file of the project', 1600);
	await page.keyboard.press('ControlOrMeta+Shift+P');
	await page.getByLabel('Command', { exact: true }).fill('mark');
	await caption(page, 'The command palette finds any action (Ctrl+Shift+P)', 1800);
	await page.keyboard.press('Escape');

	// --- Account ---
	await page.getByRole('link', { name: 'Back to projects' }).click();
	await caption(page, 'Back on the dashboard: rename, copy, archive, trash, download', 2000);
	await page.goto('/account/preferences');
	await caption(page, 'Preferences: font, theme, vim or emacs keys, dark mode', 900);
	await page.getByLabel('Appearance').selectOption('dark');
	await page.getByRole('button', { name: 'Save preferences' }).click();
	await page.waitForTimeout(1000);
	await page.goto('/projects');
	await page.getByRole('link', { name: 'My Thesis' }).click();
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible();
	await caption(page, 'Everything shown here runs on the real TexInk server', 2500);
});
