import { expect, test } from '@playwright/test';

import { cursorOnLine, newProject, signIn, someone } from '../specs/helpers';

// The editor with a compiled two-file project at desktop, tablet and phone
// sizes, for before/after comparisons of its look. LOOK_TAG names the set.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/look`;
const tag = process.env.LOOK_TAG ?? 'now';

const sizes = [
	{ name: 'desktop', width: 1440, height: 900 },
	{ name: 'laptop', width: 1180, height: 800 },
	{ name: 'tablet', width: 820, height: 1180 },
	{ name: 'tablet-landscape', width: 1180, height: 820 },
	{ name: 'phone', width: 390, height: 844 }
] as const;

for (const size of sizes) {
	test(`editor look ${size.name}`, async ({ page }) => {
		await page.setViewportSize({ width: 1440, height: 900 });
		await signIn(page, someone('sami'));
		await newProject(page, 'Thesis draft');
		await expect(page.getByTestId('code-editor').locator('.cm-content')).toHaveAttribute(
			'aria-readonly',
			'false'
		);
		await cursorOnLine(page, '\\end{document}');
		await page.keyboard.insertText(
			'Wind power is one of the largest sources of electricity in Europe.\n\\input{intro}\n'
		);
		await page.getByRole('button', { name: 'New file' }).click();
		await page.getByRole('dialog').getByLabel('Name').fill('intro.tex');
		await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
		await page.waitForTimeout(500);
		await page.keyboard.insertText('\\section{Method}\nWe forecast a day ahead.\n');
		await page.getByRole('treeitem', { name: /main\.tex/ }).click();
		await page.getByRole('button', { name: 'Compile', exact: true }).click();
		await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });
		await page.setViewportSize({ width: size.width, height: size.height });
		await page.waitForTimeout(900);
		await page.screenshot({ path: `${dir}/${tag}-${size.name}.png` });
	});
}
