import { expect, test } from '@playwright/test';

import { editor, signIn, someone, watchConsole } from './helpers';

// The template gallery: browse by category, open a template, create a
// project from it and compile it. A `?template=` link opens the gallery on
// that template.

test('start a project from a template', async ({ page }) => {
	test.setTimeout(120_000);
	const problems = watchConsole(page);
	await signIn(page, someone('tess'));

	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'From a template' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog.getByRole('heading', { name: 'Start from a template' })).toBeVisible();
	await expect(dialog.getByTestId('template-card')).toHaveCount(9);

	// Filter by category.
	await dialog.getByRole('button', { name: 'Book', exact: true }).click();
	await expect(dialog.getByTestId('template-card')).toHaveCount(1);
	await dialog.getByRole('button', { name: 'All', exact: true }).click();

	// Open the thesis, check its preview, create it.
	await dialog.getByTestId('template-card').filter({ hasText: 'Thesis' }).click();
	await expect(dialog.getByTestId('template-preview')).toBeVisible();
	await expect(dialog.getByRole('link', { name: 'Open the full PDF' })).toHaveAttribute(
		'href',
		'/api/v1/templates/thesis/preview.pdf'
	);
	await dialog.getByLabel('Project name').fill('My thesis');
	await dialog.getByRole('button', { name: 'Create project' }).click();

	await expect(page).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(editor(page)).toContainText('\\documentclass');
	await expect(page.getByRole('treeitem', { name: /chapters/ }).first()).toBeVisible();
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });

	// A link from the landing site opens the gallery on its template.
	await page.goto('/projects?template=cv');
	await expect(page.getByRole('dialog').getByLabel('Project name')).toHaveValue('Curriculum vitae');

	expect(problems).toEqual([]);
});
