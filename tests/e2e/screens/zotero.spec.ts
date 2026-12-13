import { expect, test } from '@playwright/test';

import {
	cursorOnLine,
	editor,
	fakeZotero,
	newProject,
	signIn,
	someone,
	tool
} from '../specs/helpers';

// Zotero screenshots: linking a collection, searching the library to cite,
// the inserted citation with the synced .bib, the Integrations page and the
// dialog on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/zotero`;

test('zotero screenshots', async ({ page }) => {
	test.setTimeout(120_000);
	await fakeZotero.reset();
	await page.setViewportSize({ width: 1440, height: 900 });
	await signIn(page, someone('ines'));
	await newProject(page, 'History of computing essay');
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');

	await cursorOnLine(page, '\\end{document}');
	await tool(page, 'Citation');
	const dialog = page.getByTestId('cite-dialog');
	await dialog.getByRole('button', { name: 'Connect Zotero' }).click();
	await expect(page).toHaveURL(/tool=cite/);
	const form = page.getByTestId('zotero-link-form');
	await expect(form.getByLabel('Collection').locator('option')).toHaveCount(3);
	await form.getByLabel('Collection').selectOption({ label: 'Thesis' });
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/1-link-collection.png` });

	await form.getByRole('button', { name: 'Link and sync' }).click();
	await expect(dialog.getByTestId('zotero-status')).toContainText('2 in zotero.bib');
	const local = dialog.getByTestId('cite-local');
	await local.getByRole('button', { name: /Notes on the Analytical Engine/ }).click();
	await dialog.getByLabel('Search references').fill('turing');
	await expect(dialog.getByTestId('cite-zotero-results')).toContainText('On Computable Numbers');
	await dialog.getByLabel('Search references').fill('');
	await dialog.getByLabel('Search references').fill('literate');
	const results = dialog.getByTestId('cite-zotero-results');
	await expect(results).toContainText('Literate Programming');
	await results.getByRole('button', { name: /Literate Programming/ }).click();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/2-search-and-pick.png` });

	await dialog.getByTestId('cite-bib-hint').getByRole('button').click();
	await dialog.getByTestId('cite-insert').click();
	await expect(dialog).toBeHidden();
	await expect(editor(page)).toContainText('\\cite{lovelace_notes_1843,knuth1984}');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
	await page.waitForTimeout(1500);
	await page.screenshot({ path: `${dir}/3-cited-and-compiled.png` });

	await page.getByRole('treeitem', { name: /zotero\.bib/ }).click();
	await expect(editor(page)).toContainText('@article{knuth1984,');
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/4-synced-bib.png` });

	await page.goto('/account/integrations');
	await expect(page.getByTestId('zotero-integration')).toContainText('Connected as ada-reads');
	await page.screenshot({ path: `${dir}/5-integrations.png` });

	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto(page.url().replace('/account/integrations', '/projects'));
	await page
		.getByRole('link', { name: /History of computing essay/ })
		.first()
		.click();
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');
	await tool(page, 'Citation');
	await dialog.getByLabel('Search references').fill('shannon');
	await dialog.getByLabel('Search references').fill('lamport');
	await expect(dialog.getByTestId('cite-zotero-results')).toContainText('LaTeX');
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/6-phone.png` });
});
