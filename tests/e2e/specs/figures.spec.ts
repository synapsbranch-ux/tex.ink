import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, source, watchConsole } from './helpers';

// AI figures and images against the real server and compiler and a fake
// model: a figure is drawn, previewed from a sandboxed compile, changed and
// inserted with the packages it needs; an image is generated, stored in the
// project and inserted; files are pointed at with @ in the assistant.

test('draw a figure, generate an image and point the assistant at a file', async ({ page }) => {
	test.setTimeout(180_000);
	const problems = watchConsole(page);
	await signIn(page, someone('lena'));
	await newProject(page, 'Figures paper');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('Results follow.\n\n');
	await cursorOnLine(page, '\\end{document}');

	// A figure: drawn, compiled as a preview, changed, then inserted.
	const menu = page.getByRole('button', { name: 'AI', exact: true });
	await menu.click();
	await page.getByRole('menuitem', { name: 'Draw a figure…' }).click();
	const dialog = page.getByTestId('figure-dialog');
	await dialog
		.getByLabel('Describe the figure')
		.fill('A bar chart of accuracy: baseline 71, ours 84, ours with augmentation 91.');
	await dialog.getByRole('button', { name: 'Draw' }).click();
	await expect(dialog.getByTestId('figure-preview')).toBeVisible({ timeout: 90_000 });
	await expect(dialog.getByTestId('figure-credits')).toContainText('Used');
	await dialog.getByText('Code', { exact: true }).click();
	await expect(dialog.getByTestId('figure-code')).toContainText('fill=blue!50');
	await dialog.getByLabel('What should change?').fill('Use teal bars.');
	await dialog.getByRole('button', { name: 'Change it' }).click();
	await expect(dialog.getByTestId('figure-code')).toContainText('fill=teal!60', {
		timeout: 90_000
	});
	await expect(dialog.getByTestId('figure-preview')).toBeVisible({ timeout: 90_000 });
	// Nothing reaches the document before Insert.
	expect(await source(page)).not.toContain('tikzpicture');
	await dialog.getByRole('button', { name: 'Insert' }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(() => source(page)).toContain('\\begin{figure}[htbp]');
	const text = await source(page);
	expect(text).toContain(
		'\\caption{A bar chart of accuracy: baseline 71, ours 84, ours with augmentation 91}'
	);
	expect(text).toContain('\\label{fig:a-bar-chart-of}');
	expect(text).toContain('fill=teal!60');
	// The packages went into the preamble, before \begin{document}.
	const preamble = text.split('\\begin{document}')[0] ?? '';
	expect(preamble).toContain('\\usepackage{pgfplots}');
	expect(preamble).toContain('\\pgfplotsset{compat=1.18}');
	expect(preamble).toContain('\\usepackage{tikz}');

	// The project compiles with the figure.
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('log-panel')).toContainText(/Errors\s*0/, { timeout: 60_000 });

	// An image: generated, stored in images/, then inserted.
	await cursorOnLine(page, '\\end{document}');
	await menu.click();
	await page.getByRole('menuitem', { name: 'Generate an image…' }).click();
	await dialog.getByLabel('Describe the image').fill('A lighthouse at dawn over a calm sea');
	await dialog.getByLabel('Shape').selectOption('16:9');
	await dialog.getByRole('button', { name: 'Generate' }).click();
	await expect(dialog.getByTestId('image-preview')).toBeVisible({ timeout: 30_000 });
	await expect(dialog).toContainText('images/a-lighthouse-at-dawn-over.png');
	await expect(dialog).toContainText('4 images left this month');
	await dialog.getByRole('button', { name: 'Insert' }).click();
	await expect(dialog).toBeHidden();
	// The editor shows only the lines in view: look at the end, then the top.
	await editor(page).click();
	await page.keyboard.press('ControlOrMeta+End');
	await expect
		.poll(() => source(page))
		.toContain('\\includegraphics[width=0.8\\linewidth]{images/a-lighthouse-at-dawn-over.png}');
	await page.keyboard.press('ControlOrMeta+Home');
	await expect.poll(() => source(page)).toContain('\\usepackage{graphicx}');
	await expect(page.getByRole('treeitem', { name: /images/ })).toBeVisible();

	// The assistant: point at a file with @.
	await page.getByRole('button', { name: 'Assistant' }).click();
	const assistant = page.getByTestId('assistant');
	await assistant.getByRole('button', { name: 'Mode: Agent' }).click();
	await page.getByRole('menuitem', { name: /Ask/ }).click();
	const box = assistant.getByLabel('Message to the assistant');
	await box.click();
	await box.pressSequentially('What is in @mai');
	const list = assistant.getByTestId('mention-list');
	await expect(list).toContainText('main.tex');
	await box.press('Enter');
	await expect(assistant.getByTestId('assistant-mention')).toHaveText('main.tex');
	await expect(box).toHaveValue('What is in @main.tex ');
	await box.press('Enter');
	await expect(assistant.getByTestId('assistant-text').last()).toContainText(
		'I read main.tex: it has',
		{ timeout: 30_000 }
	);
	await expect(assistant.getByTestId('assistant-mention')).toHaveCount(0);
	expect(problems).toEqual([]);
});
