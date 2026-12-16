// Prepares the demo accounts on the live app before filming (not filmed):
//   node demo-live/seed.mjs
// Ada gets her own OpenRouter key (OPENROUTER_API_KEY, typed off camera) and
// a few projects so the dashboard is not empty.
import { APP, chromium, login, VIEW } from './rec.mjs';

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: VIEW })).newPage();
await login(page, 'demo.ada@tex.ink');

// Her own AI key, so the assistant works before the server has one.
await page.goto(`${APP}/account/ai`);
const keyCard = page.getByTestId('ai-key');
await keyCard.waitFor();
if (process.env.OPENROUTER_API_KEY && !(await keyCard.getByText(/saved|sk-or-v1-…|•/i).count())) {
	await keyCard.getByLabel('OpenRouter key').fill(process.env.OPENROUTER_API_KEY);
	await keyCard.getByRole('button', { name: 'Check and save' }).click();
	await page
		.getByRole('status')
		.filter({ hasText: /accepted/ })
		.waitFor({ timeout: 30000 });
	console.log('key saved');
}

const editor = () => page.getByTestId('code-editor').locator('.cm-content');
const existing = async () => {
	await page.goto(`${APP}/projects`);
	await page.getByRole('heading', { name: 'Projects' }).waitFor();
	await page.waitForTimeout(2000);
	return page.locator('body').innerText();
};

const fromTemplate = async (template, name) => {
	if ((await existing()).includes(name)) return;
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'From a template' }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByTestId('template-card').filter({ hasText: template }).first().click();
	await dialog.getByLabel('Project name').fill(name);
	await dialog.getByRole('button', { name: 'Create project' }).click();
	await editor().waitFor({ timeout: 60000 });
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await page
		.getByTestId('compile-status')
		.filter({ hasText: /Compiled|failed|errors?/i })
		.waitFor({ timeout: 120000 });
	console.log('created', name);
};

const blank = async (name, body) => {
	if ((await existing()).includes(name)) return;
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'Blank project' }).click();
	await page.getByRole('dialog').getByLabel('Name').fill(name);
	await page.getByRole('button', { name: 'Create' }).click();
	await editor().waitFor({ timeout: 60000 });
	await page.waitForFunction(
		() =>
			document
				.querySelector('[data-testid=code-editor] .cm-content')
				?.getAttribute('aria-readonly') === 'false',
		null,
		{ timeout: 60000 }
	);
	if (body) await body();
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await page
		.getByTestId('compile-status')
		.filter({ hasText: /Compiled|failed|errors?/i })
		.waitFor({ timeout: 180000 });
	console.log('created', name);
};

const line = (text) => editor().locator('.cm-line', { hasText: text }).first();
await blank('Lab report: turbine blade loads', async () => {
	await line('\\begin{document}').click();
	await page.keyboard.press('Home');
	await page.keyboard.insertText('\\usepackage{lipsum}\n');
	await line('\\end{document}').click();
	await page.keyboard.press('Home');
	await page.keyboard.insertText('\\lipsum[1-150]\n');
});
await blank('Reading notes');
await fromTemplate('CV', 'Curriculum vitae');
await fromTemplate('Article', 'ICML workshop paper');
console.log(await existing());
await browser.close();
