import { expect, test } from '@playwright/test';

import {
	cursorOnLine,
	editor,
	fakeZotero,
	newProject,
	signIn,
	someone,
	tool,
	watchConsole
} from './helpers';

test('connect Zotero, sync a collection and cite from the library', async ({ page }) => {
	test.setTimeout(120_000);
	const problems = watchConsole(page);
	await fakeZotero.reset();
	await signIn(page, someone('zara'));
	await newProject(page, 'Reading notes');
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');

	// The Citation button opens the search; Zotero needs connecting first.
	await cursorOnLine(page, '\\end{document}');
	await tool(page, 'Citation');
	const dialog = page.getByTestId('cite-dialog');
	await expect(dialog.getByTestId('cite-local')).toContainText('No .bib file in this project yet.');
	await dialog.getByRole('button', { name: 'Connect Zotero' }).click();

	// zotero.org sends the person back to the dialog, ready to link.
	await expect(page).toHaveURL(/tool=cite/);
	const form = page.getByTestId('zotero-link-form');
	await expect(form.getByLabel('Library')).toHaveValue(/^user:/);
	await expect(form.getByLabel('Collection').locator('option')).toHaveCount(3);
	await form.getByLabel('Collection').selectOption({ label: 'Thesis' });
	await form.getByRole('button', { name: 'Link and sync' }).click();
	await expect(dialog.getByTestId('zotero-status')).toContainText('Thesis');
	await expect(dialog.getByTestId('zotero-status')).toContainText('2 in zotero.bib');

	// The synced entries are in the project's bibliography right away.
	const local = dialog.getByTestId('cite-local');
	await expect(local).toContainText('lovelace_notes_1843');
	await expect(local).toContainText('turing_computable_1936');
	await local.getByRole('button', { name: /Notes on the Analytical Engine/ }).click();

	// The search covers the whole library: an item outside the collection.
	await dialog.getByLabel('Search references').fill('literate');
	const results = dialog.getByTestId('cite-zotero-results');
	await expect(results).toContainText('Literate Programming');
	await expect(results).toContainText('new');
	await results.getByRole('button', { name: /Literate Programming/ }).click();
	await expect(dialog.getByTestId('cite-picked')).toContainText('lovelace_notes_1843');

	// The main document has no bibliography yet: one click adds it.
	await dialog.getByTestId('cite-bib-hint').getByRole('button').click();
	await expect(dialog.getByTestId('cite-bib-hint')).toBeHidden();

	await dialog.getByTestId('cite-insert').click();
	await expect(dialog).toBeHidden();
	await expect(editor(page)).toContainText('\\cite{lovelace_notes_1843,knuth1984}');
	await expect(editor(page)).toContainText('\\bibliography{zotero}');
	// The citation lands where the cursor was before going to zotero.org.
	await expect(editor(page).locator('.cm-line').first()).toHaveText('\\documentclass{article}');
	await expect(page.getByRole('treeitem', { name: /zotero\.bib/ })).toBeVisible();

	// The cited item stays in the file; a renamed item keeps its key.
	await fakeZotero.edit('LOVE1843', 'Sketch of the Analytical Engine');
	await tool(page, 'Citation');
	await dialog.getByRole('button', { name: 'Refresh from Zotero' }).click();
	await expect(dialog).toContainText('Updated from Zotero.');
	await expect(dialog.getByTestId('zotero-status')).toContainText('3 in zotero.bib');
	await dialog.getByLabel('Search references').fill('sketch');
	await expect(local).toContainText('lovelace_notes_1843');
	await expect(local).toContainText('Sketch of the Analytical Engine');
	await page.keyboard.press('Escape');

	// The project compiles with BibTeX and the PDF appears.
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible();

	// The account page shows the connection.
	await page.goto('/account/integrations');
	await expect(page.getByTestId('zotero-integration')).toContainText('Connected as ada-reads');

	expect(problems).toEqual([]);
});
