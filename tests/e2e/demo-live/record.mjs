// Films the live demo on app.tex.ink with the demo accounts:
//   node demo-live/record.mjs [scene ...]     (no names: every scene, in order)
// Each scene is one take in demo-output/live/<scene>/. Real server, real
// compiles, real AI (Ada's own OpenRouter key, see seed.mjs).
import { APP, chromium, login, POINTER, Recorder, SCALE, VIEW } from './rec.mjs';

const ADA = 'demo.ada@tex.ink';
const ALAN = 'demo.alan@tex.ink';
const GRACE = 'demo.grace@tex.ink';
const ADMIN = 'demo.admin@tex.ink';
const PROJECT = 'Wind power forecasting';

const browser = await chromium.launch();
const contexts = {};
/** A signed-in page for the account, kept for the whole run. */
async function as(email, view = VIEW, where = undefined) {
	const key = `${email}-${view.width}${where ? where.path : ''}`;
	if (contexts[key]) return contexts[key];
	const isPhone = view.width < 600;
	const ctx = await browser.newContext({
		viewport: view,
		deviceScaleFactor: isPhone ? 3 : SCALE,
		isMobile: isPhone,
		hasTouch: isPhone
	});
	await ctx.addInitScript(POINTER);
	const page = await ctx.newPage();
	page.setDefaultTimeout(30000);
	for (let attempt = 1; ; attempt++) {
		try {
			await login(page, email, where);
			break;
		} catch (e) {
			if (attempt >= 3) throw e;
			await page.waitForTimeout(31000);
		}
	}
	contexts[key] = page;
	return page;
}

const editor = (page) => page.getByTestId('code-editor').locator('.cm-content');
const line = (page, text) => editor(page).locator('.cm-line', { hasText: text }).first();
const ready = (page) =>
	page.waitForFunction(
		() =>
			document
				.querySelector('[data-testid=code-editor] .cm-content')
				?.getAttribute('aria-readonly') === 'false',
		null,
		{ timeout: 60000 }
	);
const compiled = (page, timeout = 120000) =>
	page
		.getByTestId('compile-status')
		.filter({ hasText: /^Compiled$/ })
		.waitFor({ timeout });

async function open(page, name) {
	await page.goto(`${APP}/projects`);
	await page.getByRole('heading', { name: 'Projects' }).waitFor();
	await page.getByText(name, { exact: true }).first().click();
	await editor(page).waitFor({ timeout: 60000 });
	await ready(page);
	await page.waitForTimeout(800);
}

async function ensure(page) {
	const fine =
		page.url().includes('/project/') &&
		(await editor(page).isVisible()) &&
		(await page.getByText(PROJECT, { exact: true }).first().isVisible());
	if (!fine) await open(page, PROJECT);
}

async function tool(r, name) {
	const toolbar = r.page.getByRole('toolbar', { name: 'Formatting' });
	const button = toolbar.getByRole('button', { name, exact: true });
	if (await button.isVisible()) return r.click(button);
	await r.click(toolbar.getByRole('button', { name: 'More tools' }));
	await r.wait(400);
	await r.click(r.page.getByRole('menuitem', { name }));
}

/** Scrolls the editor back to the first line. */
async function toTop(page) {
	await page.keyboard.press('Escape').catch(() => {});
	await editor(page).click({ position: { x: 200, y: 10 } });
	await page.keyboard.press('ControlOrMeta+Home');
	await page.waitForTimeout(500);
}

/** Types @ and picks the person from the list. */
async function mention(r, name) {
	await r.type('@', 120);
	const option = r.page
		.getByRole('listbox', { name: 'Mention someone' })
		.getByRole('option', { name: new RegExp(name) });
	await option.waitFor({ timeout: 10000 });
	await r.wait(700);
	await r.click(option);
	await r.wait(300);
}

/** Waits until the element's text stops changing for `quiet` ms. */
async function waitQuiet(page, target, quiet, timeout) {
	const end = Date.now() + timeout;
	let last = '';
	let since = Date.now();
	while (Date.now() < end) {
		const now = await target.innerText().catch(() => '');
		if (now !== last) {
			last = now;
			since = Date.now();
		} else if (Date.now() - since >= quiet) return;
		await page.waitForTimeout(500);
	}
}

async function pdfScroll(r, steps, dy = 140) {
	await r.move(r.page.getByTestId('pdf-viewer'));
	for (let i = 0; i < steps; i++) {
		await r.page.mouse.wheel(0, dy);
		await r.wait(110);
	}
}

// ------------------------------------------------------------------ scenes
const SCENES = {
	async landing() {
		const ctx = await browser.newContext({ viewport: VIEW, deviceScaleFactor: SCALE });
		await ctx.addInitScript(POINTER);
		const page = await ctx.newPage();
		await page.goto('https://tex.ink/');
		await page.waitForTimeout(2000);
		const r = new Recorder(page);
		await r.start('landing');
		await r.wait(1500);
		await r.focus({ x: 260, y: 120, width: 920, height: 360 });
		await r.wait(2600);
		r.wide();
		for (let i = 0; i < 16; i++) {
			await page.mouse.wheel(0, 110);
			await r.wait(120);
		}
		await r.wait(2200);
		for (let i = 0; i < 16; i++) {
			await page.mouse.wheel(0, 140);
			await r.wait(120);
		}
		await r.wait(2200);
		await r.stop();
		await ctx.close();
	},

	async signin() {
		const ctx = await browser.newContext({ viewport: VIEW, deviceScaleFactor: SCALE });
		await ctx.addInitScript(POINTER);
		const page = await ctx.newPage();
		await page.goto(`${APP}/projects`);
		await page.getByRole('button', { name: 'Sign in', exact: true }).waitFor();
		await page.waitForTimeout(800);
		const r = new Recorder(page);
		await r.start('signin');
		await r.wait(800);
		await r.focus({ x: 420, y: 180, width: 600, height: 520 });
		await r.wait(1200);
		await r.move(page.getByRole('button', { name: 'Sign in', exact: true }));
		r.fast(2.5);
		await login(page, GRACE);
		r.normal();
		r.wide();
		await r.wait(1800);
		await r.stop();
		await ctx.close();
	},

	async dashboard() {
		const page = await as(ADA);
		await page.goto(`${APP}/projects`);
		await page.getByRole('heading', { name: 'Projects' }).waitFor();
		// A fresh copy of the main project each take.
		const old = page.getByRole('button', { name: `Actions for ${PROJECT}` });
		while (await old.count()) {
			await old.first().click();
			await page.getByRole('menuitem', { name: /Move to trash|Delete/ }).click();
			const confirm = page
				.getByRole('dialog')
				.getByRole('button', { name: /Move to trash|Delete/ });
			if (await confirm.count()) await confirm.click();
			await page.waitForTimeout(1500);
		}
		await page.waitForTimeout(1000);
		const r = new Recorder(page);
		await r.start('dashboard');
		await r.wait(1400);
		await r.click(page.getByRole('button', { name: 'New project' }));
		await r.wait(700);
		await r.focus(page.getByRole('menu'), 120);
		await r.wait(1400);
		await r.click(page.getByRole('menuitem', { name: 'From a template' }));
		const gallery = page.getByRole('dialog');
		await gallery.getByTestId('template-card').first().waitFor();
		r.wide();
		await r.wait(2200);
		await r.click(gallery.getByTestId('template-card').filter({ hasText: 'Thesis' }).first());
		await gallery.getByTestId('template-preview').waitFor();
		await r.focus(gallery, 0);
		await r.wait(2600);
		r.wide();
		await page.keyboard.press('Escape');
		await r.wait(600);
		await r.click(page.getByRole('button', { name: 'New project' }));
		await r.wait(600);
		await r.click(page.getByRole('menuitem', { name: 'Blank project' }));
		await r.wait(400);
		await r.focus(page.getByRole('dialog'), 60);
		await page.getByRole('dialog').getByLabel('Name').click();
		await page.keyboard.press('ControlOrMeta+A');
		await r.type(PROJECT, 55);
		await r.wait(500);
		await r.click(page.getByRole('button', { name: 'Create' }));
		r.wide();
		await editor(page).waitFor({ timeout: 60000 });
		await ready(page);
		await r.wait(2600);
		await r.stop();
	},

	async writing() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('writing');
		await r.wait(600);
		await r.click(line(page, '\\usepackage[utf8]{inputenc}'));
		await page.keyboard.press('End');
		await page.keyboard.press('Enter');
		await r.focus(page.getByTestId('code-editor'), 0);
		await r.type('\\usepackage{amsm');
		await r.wait(1400);
		await page.keyboard.press('Enter');
		await r.wait(900);
		await r.click(line(page, '\\section{Introduction}'));
		await page.keyboard.press('End');
		await page.keyboard.press('Enter');
		await page.keyboard.press('Enter');
		await r.type('\\subsec');
		await r.wait(1000);
		await page.keyboard.press('Enter');
		await r.type('Our approach');
		await page.keyboard.press('End');
		await page.keyboard.press('Enter');
		await r.type('Our model is pretty good at guessing how much power we get.', 30);
		await page.keyboard.press('Enter');
		await r.type('It forecasts the output ', 30);
		r.wide();
		await tool(r, 'Bold');
		await r.type('a full day ahead', 40);
		await page.keyboard.press('ArrowRight');
		await r.type(', hour by hour.', 40);
		await r.wait(1400);
		await r.stop();
	},

	async packages() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('packages');
		await r.wait(500);
		await tool(r, 'Packages');
		const dialog = page.getByRole('dialog');
		await dialog.waitFor();
		await r.focus(dialog, 20);
		await r.wait(1400);
		await r.click(page.getByLabel('Package name'));
		await r.type('draw circuit diagrams', 50);
		const results = page.getByTestId('package-search');
		await results.getByRole('button', { name: /^Add / }).first().waitFor({ timeout: 30000 });
		await r.wait(2200);
		await r.click(
			results
				.getByRole('button', { name: 'Add circuitikz' })
				.or(results.getByRole('button', { name: /^Add / }).first())
				.first()
		);
		await r.wait(2200);
		await page.keyboard.press('Escape');
		r.wide();
		await r.wait(1200);
		await r.stop();
	},

	async compile() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('compile');
		await r.wait(500);
		await r.click(page.getByRole('button', { name: 'Compile', exact: true }));
		r.fast(2);
		await compiled(page);
		r.normal();
		await page.getByTestId('pdf-viewer').locator('canvas').first().waitFor();
		await r.wait(600);
		await r.focus(page.getByTestId('pdf-viewer'), 0);
		await r.wait(2600);
		r.wide();
		await r.wait(800);
		await r.click(line(page, 'full day ahead'), { modifiers: ['ControlOrMeta'] });
		await page.getByTestId('pdf-highlight').first().waitFor();
		await r.wait(300);
		await r.focus(page.getByTestId('pdf-highlight').first(), 140);
		await r.wait(2400);
		r.wide();
		await r.wait(800);
		await r.stop();
	},

	async errors() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('errors');
		await r.click(line(page, 'hour by hour'));
		await page.keyboard.press('End');
		await page.keyboard.press('Enter');
		await r.type('The error falls to \\percent{9} on windy days.', 40);
		await r.wait(400);
		await r.click(page.getByRole('button', { name: 'Compile', exact: true }));
		const log = page.getByTestId('log-panel');
		await log.getByRole('button', { name: 'Explain' }).first().waitFor({ timeout: 120000 });
		await r.wait(600);
		await r.focus(log, 20);
		await r.wait(2200);
		await r.click(log.getByRole('button', { name: 'Explain' }).first());
		const dialog = page.getByTestId('ai-dialog');
		await dialog.waitFor();
		r.fast(3);
		await dialog.getByRole('button', { name: 'Done' }).waitFor({ timeout: 90000 });
		await dialog.getByTestId('ai-result').waitFor();
		await r.wait(1500);
		r.normal();
		await r.focus(dialog, 10);
		await r.wait(3200);
		await r.click(dialog.getByRole('button', { name: 'Done' }));
		r.wide();
		await r.wait(500);
		await r.click(log.getByRole('button', { name: 'Fix with AI' }).first());
		r.fast(3);
		await dialog.getByRole('button', { name: 'Accept' }).waitFor({ timeout: 90000 });
		await r.wait(1200);
		r.normal();
		await r.focus(dialog, 10);
		await r.wait(2600);
		await r.click(dialog.getByRole('button', { name: 'Accept' }));
		r.wide();
		await r.wait(500);
		await r.click(page.getByRole('button', { name: 'Compile', exact: true }));
		r.fast(2);
		await compiled(page);
		r.normal();
		await r.wait(1800);
		await r.stop();
	},

	async agent() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('agent');
		await r.wait(500);
		await r.click(page.getByRole('button', { name: 'Assistant', exact: true }));
		const assistant = page.getByTestId('assistant');
		await assistant.getByLabel('Message to the assistant').waitFor();
		await r.wait(800);
		await r.focus(assistant, 0);
		await r.click(assistant.getByLabel('Message to the assistant'));
		await r.type(
			'Write the introduction of my paper on wind power forecasting, with one equation, then compile it',
			30
		);
		await r.wait(500);
		await page.keyboard.press('Enter');
		await r.wait(2500);
		r.wide();
		await r.wait(1500);
		await r.focus(page.getByTestId('code-editor'), 0);
		r.fast(3);
		const answer = assistant.getByTestId('assistant-answer').last();
		await answer
			.getByTestId('assistant-changes')
			.getByRole('button', { name: 'Undo' })
			.waitFor({ timeout: 300000 });
		await waitQuiet(page, assistant, 4000, 240000);
		r.normal();
		r.wide();
		await r.wait(1200);
		await r.focus(assistant, 0);
		await r.move(answer.getByTestId('assistant-changes').getByRole('button', { name: 'Undo' }));
		await r.wait(2800);
		r.wide();
		await r.click(page.getByRole('button', { name: 'Compile', exact: true }));
		r.fast(2);
		await compiled(page).catch(() => {});
		r.normal();
		await r.wait(500);
		await r.focus(page.getByTestId('pdf-viewer'), 0);
		await r.wait(3000);
		r.wide();
		await r.click(page.getByRole('button', { name: 'Assistant', exact: true }));
		await r.wait(800);
		await r.stop();
	},

	async rephrase() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('rephrase');
		const sentence = line(page, 'pretty good at guessing');
		await r.click(sentence);
		await page.keyboard.press('Home');
		await page.keyboard.press('Shift+End');
		await r.wait(700);
		await r.click(page.getByRole('button', { name: 'AI', exact: true }));
		await r.wait(500);
		await r.focus(page.getByRole('menu'), 40);
		await r.wait(1500);
		await r.click(page.getByRole('menuitem', { name: 'Rephrase selection' }));
		const ai = page.getByTestId('ai-dialog');
		await ai.waitFor();
		r.fast(3);
		await ai
			.getByRole('button', { name: 'Accept' })
			.and(page.locator(':enabled'))
			.waitFor({ timeout: 90000 });
		await r.wait(800);
		r.normal();
		await r.focus(ai, 10);
		await r.wait(3000);
		await r.click(ai.getByRole('button', { name: 'Accept' }));
		r.wide();
		await r.wait(1800);
		await r.stop();
	},

	async figure() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('figure');
		await r.click(line(page, '\\end{document}'));
		await page.keyboard.press('Home');
		await r.click(page.getByRole('button', { name: 'AI', exact: true }));
		await r.wait(400);
		await r.click(page.getByRole('menuitem', { name: 'Draw a figure…' }));
		const figure = page.getByTestId('figure-dialog');
		await r.focus(figure, 10);
		await r.click(figure.getByLabel('Describe the figure'));
		await r.type('Measured and forecast wind power over 24 hours', 40);
		await r.wait(400);
		await r.click(figure.getByRole('button', { name: 'Draw' }));
		r.fast(4);
		await figure.getByTestId('figure-preview').waitFor({ timeout: 240000 });
		await figure
			.getByRole('button', { name: 'Insert' })
			.and(page.locator(':enabled'))
			.waitFor({ timeout: 240000 });
		r.normal();
		await r.wait(3000);
		await r.click(figure.getByLabel('What should change?'));
		await r.type('Make the measured line teal and dashed', 40);
		await r.click(figure.getByRole('button', { name: 'Change it' }));
		r.fast(4);
		await r.wait(3000);
		await figure
			.getByRole('button', { name: 'Insert' })
			.and(page.locator(':enabled'))
			.waitFor({ timeout: 240000 });
		await figure.getByTestId('figure-preview').waitFor({ timeout: 240000 });
		r.normal();
		await r.wait(3000);
		await r.click(figure.getByRole('button', { name: 'Insert' }));
		r.wide();
		await r.wait(1200);
		await r.stop();
	},

	async image() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('image');
		await r.click(line(page, '\\end{document}'));
		await page.keyboard.press('Home');
		await r.click(page.getByRole('button', { name: 'AI', exact: true }));
		await r.wait(400);
		await r.click(page.getByRole('menuitem', { name: 'Generate an image…' }));
		const figure = page.getByTestId('figure-dialog');
		await r.focus(figure, 10);
		await r.click(figure.getByLabel('Describe the image'));
		await r.type('A row of wind turbines on a hill at sunset, soft illustration', 35);
		await figure
			.getByLabel('Shape')
			.selectOption('16:9')
			.catch(() => {});
		await r.wait(300);
		await r.click(figure.getByRole('button', { name: 'Generate' }));
		r.fast(5);
		await figure.getByTestId('image-preview').waitFor({ timeout: 240000 });
		r.normal();
		await r.wait(3200);
		await r.click(figure.getByRole('button', { name: 'Insert' }));
		r.wide();
		await r.wait(600);
		await r.click(page.getByRole('button', { name: 'Compile', exact: true }));
		r.fast(2);
		await compiled(page).catch(() => {});
		r.normal();
		await pdfScroll(r, 8);
		await r.focus(page.getByTestId('pdf-viewer'), 0);
		await r.wait(3200);
		r.wide();
		await r.wait(600);
		await r.stop();
	},

	async spellcheck() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('spellcheck');
		await r.click(line(page, '\\maketitle'));
		await page.keyboard.press('ControlOrMeta+End');
		await r.wait(600);
		await r.click(line(page, '\\end{document}'));
		await page.keyboard.press('Home');
		await page.keyboard.press('Enter');
		await page.keyboard.press('ArrowUp');
		await r.focus(page.getByTestId('code-editor'), 0);
		await r.type('Forecasts help grid operators plan reserves more acurately.', 40);
		const errors = editor(page).locator('.cm-spell-error');
		await errors.first().waitFor({ timeout: 20000 });
		await r.wait(1200);
		await r.move(errors.first());
		await errors.first().click({ button: 'right' });
		const menu = page.getByRole('menu', { name: /^Spelling of/ });
		await menu.waitFor();
		await r.wait(1600);
		await r.click(menu.getByRole('menuitem', { name: 'accurately', exact: true }));
		await r.wait(1600);
		r.wide();
		await r.wait(600);
		await r.stop();
	},

	async share() {
		const page = await as(ADA);
		await ensure(page);
		const r = new Recorder(page);
		await r.start('share');
		await r.click(page.getByRole('button', { name: 'Share', exact: true }));
		const share = page.getByTestId('share-dialog');
		await share.getByTestId('member-row').first().waitFor();
		await r.focus(share, 10);
		await r.wait(800);
		await r.click(share.getByTestId('invite-email'));
		await r.type(ALAN, 45);
		await r.wait(400);
		await share.getByTestId('invite-role').selectOption('editor');
		await r.wait(300);
		await r.click(share.getByTestId('invite-submit'));
		await share.getByTestId('invitation-row').first().waitFor();
		await r.wait(2000);
		await r.click(share.getByRole('tab', { name: 'Links' }));
		await r.wait(1000);
		const pub = share.getByTestId('link-public');
		if (!(await pub.getByTestId('link-url-public').count())) await r.click(pub.getByRole('switch'));
		await pub.getByTestId('link-url-public').waitFor();
		await r.wait(2200);
		await page.keyboard.press('Escape');
		r.wide();
		await r.wait(600);
		await r.stop();
	},

	async collab() {
		const page = await as(ADA);
		await ensure(page);
		const alan = await as(ALAN);
		await alan.goto(`${APP}/projects`);
		const invitations = alan.getByTestId('invitations');
		const r = new Recorder(page);
		const r2 = new Recorder(alan);
		await r2.start('collab-alan');
		await r2.wait(1200);
		await invitations.waitFor({ timeout: 30000 });
		await r2.focus(invitations, 20);
		await r2.wait(2000);
		await r2.click(invitations.getByRole('button', { name: 'Accept' }).first());
		await editor(alan).waitFor({ timeout: 60000 });
		await ready(alan);
		r2.wide();
		await r2.wait(1500);
		await r2.stop();
		await r.start('collab');
		await r.wait(1500);
		await r.focus(page.getByTestId('code-editor'), 0);
		await line(alan, '\\section{Introduction}').click();
		await alan.keyboard.press('End');
		await alan.keyboard.press('Enter');
		await alan.keyboard.type('We compare our forecasts with those of the grid operator.', {
			delay: 70
		});
		await r.wait(2500);
		r.wide();
		await r.wait(1000);
		await r.stop();
	},

	async comments() {
		const page = await as(ADA);
		const alan = await as(ALAN);
		await ensure(page);
		await ensure(alan);
		await toTop(page);
		await toTop(alan);
		const r = new Recorder(page);
		await r.start('comments');
		await r.click(line(page, 'compare our forecasts'));
		await page.keyboard.press('Home');
		await page.keyboard.press('Shift+End');
		await r.wait(500);
		await r.click(page.getByRole('button', { name: 'Add comment' }));
		const draft = page.getByTestId('comment-draft');
		await r.focus(draft, 120);
		await r.click(draft.getByLabel('New comment'));
		await r.type('Which operator? Let us cite their 2025 report. ', 40);
		await mention(r, 'Alan Turing');
		await r.click(draft.getByRole('button', { name: 'Comment', exact: true }));
		await r.wait(1500);
		const thread = alan.getByTestId('comment-thread').last();
		await alan
			.getByRole('tab', { name: /Review/ })
			.click()
			.catch(() => {});
		await thread.waitFor({ timeout: 20000 }).catch(() => {});
		await thread
			.getByLabel('Reply')
			.fill('RTE, their 2025 annual report. Adding it.')
			.catch(() => {});
		await thread
			.getByRole('button', { name: 'Reply', exact: true })
			.click()
			.catch(() => {});
		await r.wait(2500);
		r.wide();
		await r.wait(800);
		await r.stop();
	},

	async suggest() {
		const page = await as(ADA);
		const alan = await as(ALAN);
		await ensure(page);
		await ensure(alan);
		await toTop(page);
		await toTop(alan);
		// Undo earlier takes: reject pending suggestions, trim the line.
		const panel = page.getByTestId('review-panel');
		if (!(await panel.isVisible())) await page.getByRole('tab', { name: /Review/ }).click();
		await panel.waitFor();
		const rejectAll = panel.getByRole('button', { name: 'Reject all' });
		if (await rejectAll.isVisible()) {
			await rejectAll.click();
			await page.waitForTimeout(1500);
		}
		const target = line(page, 'We compar');
		if (
			(await target.innerText()).trim() !==
			'We compare our forecasts with those of the grid operator.'
		) {
			await target.click({ clickCount: 3 });
			await page.waitForTimeout(300);
			await page.keyboard.insertText('We compare our forecasts with those of the grid operator.\n');
			await page.waitForTimeout(1000);
			console.log('line 20 now:', await line(page, 'We compar').innerText());
		}
		await alan.getByRole('button', { name: /^Editing mode/ }).click();
		await alan.getByRole('menuitem', { name: /^Suggesting/ }).click();
		const r = new Recorder(page);
		await r.start('suggest');
		await r.wait(800);
		await r.focus(page.getByTestId('code-editor'), 0);
		await line(alan, 'compare our forecasts').click();
		await alan.keyboard.press('End');
		await alan.keyboard.type(' On average, ours are 20% more accurate.', { delay: 60 });
		await r.wait(2200);
		r.wide();
		if (!(await panel.isVisible())) await r.click(page.getByRole('tab', { name: /Review/ }));
		await panel.getByTestId('suggestion').first().waitFor();
		await r.focus(panel, 0);
		await r.wait(2200);
		await r.click(panel.getByTestId('suggestion').first().getByRole('button', { name: 'Accept' }));
		await r.wait(2000);
		r.wide();
		await r.wait(600);
		await r.stop();
		await alan.getByRole('button', { name: /^Editing mode/ }).click();
		await alan.getByRole('menuitem', { name: /^Editing/ }).click();
	},

	async chat() {
		const page = await as(ADA);
		const alan = await as(ALAN);
		await ensure(page);
		await ensure(alan);
		// Clear earlier takes' messages.
		for (const p of [page, alan]) {
			await p.getByRole('tab', { name: 'Chat', exact: true }).click();
			const panel = p.getByTestId('chat-panel');
			await panel.waitFor();
			for (let i = 0; i < 10; i++) {
				const del = panel.getByRole('button', { name: 'Delete message' });
				if (!(await del.count())) break;
				await del.first().click({ force: true });
				const ok = p.getByRole('alertdialog').getByRole('button', { name: /Delete/ });
				if (await ok.count()) await ok.click();
				await p.waitForTimeout(700);
			}
		}
		await page
			.getByRole('tab', { name: 'Files', exact: true })
			.click()
			.catch(() => {});
		await alan
			.getByRole('tab', { name: 'Files', exact: true })
			.click()
			.catch(() => {});
		const r = new Recorder(page);
		await r.start('chat');
		await r.click(page.getByRole('tab', { name: 'Chat', exact: true }));
		const chat = page.getByTestId('chat-panel');
		await chat.waitFor();
		await r.focus(chat, 0);
		const box = chat.getByLabel('Message', { exact: true });
		await r.click(box);
		await mention(r, 'Alan Turing');
		await r.type(' the introduction is ready for you to read.', 35);
		await page.keyboard.press('Enter');
		await r.wait(1500);
		await alan.getByRole('tab', { name: 'Chat', exact: true }).click();
		const box2 = alan.getByTestId('chat-panel').getByLabel('Message', { exact: true });
		await box2.click();
		await box2.pressSequentially('On it, reading now.', { delay: 70 });
		await alan.keyboard.press('Enter');
		await r.wait(2600);
		r.wide();
		await r.wait(600);
		await r.stop();
	},

	async history() {
		const page = await as(ADA);
		const r = new Recorder(page);
		await r.start('history');
		await r.click(page.getByRole('tab', { name: 'History' }));
		const history = page.getByTestId('history-panel');
		await history.waitFor();
		await r.focus(history, 0);
		await r.wait(1000);
		await r.click(history.getByRole('button', { name: 'Label the current version' }));
		await history.getByLabel('Version label').click();
		await r.type('Draft for Alan', 45);
		await r.click(history.getByRole('button', { name: 'Save' }));
		await r.wait(1200);
		r.wide();
		await r.click(history.getByTestId('history-version').last());
		const view = page.getByTestId('history-view');
		await view.waitFor();
		await r.wait(1200);
		await r.click(view.getByRole('button', { name: 'Vs. now' })).catch(() => {});
		await r.wait(1000);
		await r.focus(view, 0);
		await r.wait(3000);
		r.wide();
		await r.click(view.getByRole('button', { name: 'Close history' }));
		await r.wait(600);
		await r.stop();
	},

	async mcp() {
		const page = await as(ADA);
		await ensure(page);
		const projectId = page.url().includes('/project/')
			? page.url().split('/project/')[1].split(/[?#]/)[0]
			: null;
		await page.goto(`${APP}/account/tokens`);
		await page.getByLabel('Name').waitFor();
		const r = new Recorder(page);
		await r.start('mcp');
		await r.wait(800);
		await r.click(page.getByLabel('Name'));
		await r.type('Claude', 60);
		await page.getByLabel('Access').selectOption('write');
		await r.click(page.getByRole('button', { name: 'Create token' }));
		await page.getByTestId('mcp-help').waitFor();
		const token = (await page.getByTestId('new-token').textContent())?.trim() ?? '';
		// Hide the secret before the camera gets close.
		await page
			.getByTestId('new-token')
			.evaluate((el) => (el.textContent = 'tex_••••••••••••••••••••••••••••••••'));
		await r.move(page.getByTestId('mcp-help'));
		await r.focus(page.getByTestId('mcp-help'), 20);
		await r.wait(3200);
		r.wide();
		const call = await fetch(`${APP}/mcp`, {
			method: 'POST',
			headers: {
				authorization: `Bearer ${token}`,
				accept: 'application/json, text/event-stream',
				'content-type': 'application/json',
				'mcp-protocol-version': '2025-06-18'
			},
			body: JSON.stringify({
				jsonrpc: '2.0',
				id: 1,
				method: 'tools/call',
				params: {
					name: 'suggest_edit',
					arguments: {
						project_id: projectId,
						path: 'main.tex',
						old_text: '\\section{Introduction}',
						new_text: '\\section{Introduction}\\label{sec:intro}'
					}
				}
			})
		});
		console.log('mcp', call.status, (await call.text()).slice(0, 200));
		await page.goto(`${APP}/project/${projectId}`);
		await editor(page).waitFor();
		await ready(page);
		await r.click(page.getByRole('tab', { name: /Review/ }));
		const suggestion = page.getByTestId('review-panel').getByTestId('suggestion').first();
		await suggestion.waitFor();
		await r.focus(page.getByTestId('review-panel'), 0);
		await r.wait(2400);
		await r.click(suggestion.getByRole('button', { name: 'Accept' }));
		await r.wait(1600);
		r.wide();
		await r.stop();
	},

	async models() {
		const page = await as(ADA);
		await page.goto(`${APP}/account/ai`);
		await page.getByTestId('ai-models').waitFor();
		const r = new Recorder(page);
		await r.start('models');
		await r.wait(1200);
		await r.focus(page.getByTestId('ai-models'), 20);
		await r.click(page.getByTestId('model-picker-agent'));
		await r.wait(1800);
		const option = page.getByTestId('model-option').filter({ hasText: 'Claude' }).first();
		await r.move(option);
		await r.wait(700);
		await r.click(option);
		await r.wait(900);
		await r.click(page.getByTestId('model-picker-image'));
		await r.wait(1500);
		await page.keyboard.press('Escape');
		r.wide();
		const keyCard = page.getByTestId('ai-key');
		await keyCard.scrollIntoViewIfNeeded();
		await r.wait(600);
		await r.focus(keyCard, 20);
		await r.wait(2800);
		r.wide();
		await r.stop();
	},

	async teams() {
		const page = await as(ADA);
		await page.goto(`${APP}/teams`);
		await page.getByRole('button', { name: 'New team' }).waitFor();
		const r = new Recorder(page);
		await r.start('teams');
		await r.wait(800);
		await r.click(page.getByRole('button', { name: 'New team' }));
		await page.getByLabel('Team name').click();
		await r.type('Wind Energy Lab', 60);
		await r.wait(400);
		await r.click(page.getByRole('button', { name: 'Create team' }));
		await page.getByRole('heading', { name: 'Wind Energy Lab' }).waitFor();
		await r.wait(1500);
		const upgrade = page.getByTestId('team-upgrade');
		if (await upgrade.count()) {
			await r.focus(upgrade, 20);
			await r.wait(2600);
			r.wide();
		}
		for (const tab of ['Projects', 'Templates', 'Usage']) {
			const t = page.getByRole('tab', { name: tab });
			if (await t.count()) {
				await r.click(t);
				await r.wait(1300);
			}
		}
		await r.wait(800);
		await r.stop();
	},

	async plans() {
		const page = await as(ADA);
		await page.goto(`${APP}/account/plan`);
		const plans = page.getByTestId('billing-plans');
		await plans.waitFor();
		const r = new Recorder(page);
		await r.start('plans');
		await r.wait(1000);
		await r.focus(plans, 20);
		await r.wait(1500);
		await r.click(plans.getByRole('radio', { name: /Yearly/ }));
		await r.wait(1800);
		await r.click(plans.getByRole('radio', { name: /Monthly/ }));
		await r.wait(1500);
		await r.move(
			plans.getByTestId('billing-plan').filter({ hasText: 'Pro' }).getByRole('button').first()
		);
		await r.wait(1800);
		r.wide();
		await r.stop();
	},

	async print() {
		const page = await as(ADA);
		await open(page, 'Lab report: turbine blade loads');
		await page.getByTestId('pdf-viewer').locator('canvas').first().waitFor({ timeout: 60000 });
		const r = new Recorder(page);
		await r.start('print');
		await r.wait(800);
		await r.click(page.getByRole('button', { name: 'Print', exact: true }));
		const print = page.getByTestId('print-dialog');
		await print.waitFor();
		await r.focus(print, 0);
		await r.wait(1200);
		await r.click(print.getByRole('radio', { name: /Hardcover book/ }));
		await r.wait(500);
		await r.click(print.getByRole('button', { name: 'One copy more' }));
		await r.wait(400);
		await r.click(print.getByRole('radio', { name: /Standard colou?r/ }));
		await r.wait(700);
		await r.click(print.getByRole('button', { name: 'Continue to cover' }));
		r.fast(3);
		await print.getByTestId('figure-preview').waitFor({ timeout: 120000 });
		r.normal();
		await r.wait(900);
		await r.click(print.getByRole('radio', { name: 'Crimson' }));
		await r.click(print.getByLabel('Subtitle'));
		await r.type('Field measurements, 2026', 45);
		await r.click(print.getByRole('button', { name: 'Update preview' }));
		r.fast(3);
		await print
			.getByRole('button', { name: 'Redraw' })
			.and(page.locator(':enabled'))
			.waitFor({ timeout: 120000 });
		r.normal();
		await r.focus(print.getByTestId('figure-preview'), 10);
		await r.wait(3000);
		await r.focus(print, 0);
		await r.click(print.getByRole('button', { name: 'Continue to delivery' }));
		await r.wait(500);
		await r.click(print.getByLabel('Address', { exact: true }));
		await r.type('8 rue des Lilas', 30);
		await r.click(print.getByLabel('City'));
		await r.type('Lyon', 40);
		await r.click(print.getByLabel('Postcode'));
		await r.type('69003', 40);
		await r.click(print.getByLabel('Country code'));
		await r.type('FR', 60);
		await r.click(print.getByLabel('Phone'));
		await r.type('+33 4 72 00 00 00', 25);
		await print.getByLabel('Phone').blur();
		await r.wait(2500);
		await r.wait(1500);
		r.wide();
		await page.keyboard.press('Escape');
		await r.wait(500);
		await r.stop();
	},

	async notifications() {
		const page = await as(ADA);
		await page.goto(`${APP}/projects`);
		await page.getByRole('heading', { name: 'Projects' }).waitFor();
		const r = new Recorder(page);
		await r.start('notifications');
		await r.wait(1000);
		const bell = page.getByTestId('notification-bell');
		await r.click(bell);
		const list = page.getByTestId('notification-list');
		await list.waitFor();
		await r.focus(list, 20);
		await r.wait(3000);
		await page.keyboard.press('Escape');
		r.wide();
		await r.wait(500);
		await r.click(page.getByRole('link', { name: 'Account' }).first());
		await r.wait(800);
		await r.click(page.getByRole('link', { name: 'Notifications' }).first()).catch(() => {});
		await r.wait(2600);
		await r.stop();
	},

	async publicpage() {
		const page = await as(ADA);
		await open(page, PROJECT);
		await page.getByRole('button', { name: 'Share', exact: true }).click();
		const share = page.getByTestId('share-dialog');
		await share.getByRole('tab', { name: 'Links' }).click();
		const url = await share.getByTestId('link-url-public').inputValue();
		await page.keyboard.press('Escape');
		const ctx = await browser.newContext({ viewport: VIEW, deviceScaleFactor: SCALE });
		await ctx.addInitScript(POINTER);
		const guest = await ctx.newPage();
		await guest.goto(url);
		await guest.getByTestId('public-view').waitFor();
		await guest.waitForTimeout(2500);
		const r = new Recorder(guest);
		await r.start('publicpage');
		await r.wait(2500);
		await r.move(guest.getByTestId('pdf-viewer').or(guest.getByTestId('public-view')).first());
		for (let i = 0; i < 10; i++) {
			await guest.mouse.wheel(0, 150);
			await r.wait(140);
		}
		await r.wait(2500);
		await r.stop();
		await ctx.close();
	},

	async phone() {
		const page = await as(ADA, { width: 390, height: 844 });
		await open(page, PROJECT);
		const r = new Recorder(page);
		await r.start('phone');
		await r.wait(2000);
		for (const name of [/Files/, /PDF/, /Assistant/, /Source|Code|Editor/]) {
			const b = page.getByRole('tab', { name }).or(page.getByRole('button', { name })).first();
			if (await b.count()) {
				await b.tap().catch(() => b.click());
				await r.wait(2200);
			}
		}
		await r.wait(1000);
		await r.stop();
	},

	async dark() {
		const page = await as(ADA);
		await page.goto(`${APP}/account/preferences`);
		const look = page.getByLabel('Appearance');
		await look.waitFor();
		const r = new Recorder(page);
		await r.start('dark');
		await r.wait(1000);
		await r.focus(look, 160);
		await r.move(look);
		await look.selectOption('dark');
		await r.wait(1200);
		const syntax = page.getByLabel('Syntax theme');
		await r.move(syntax);
		await syntax.selectOption({ label: 'Dracula' });
		await r.wait(900);
		const save = page.getByRole('button', { name: 'Save preferences' });
		if (await save.isEnabled()) await r.click(save);
		await r.wait(1200);
		r.wide();
		await open(page, PROJECT);
		await r.wait(3500);
		await r.stop();
		await page.goto(`${APP}/account/preferences`);
		await page.getByLabel('Appearance').selectOption('light');
		await page.getByLabel('Syntax theme').selectOption({ label: 'TexInk' });
		if (await save.isEnabled()) await save.click();
		await page.waitForTimeout(1500);
	},

	async admin() {
		const page = await as(ADMIN, VIEW, { path: '/admin', heading: 'Overview' });
		const r = new Recorder(page);
		await r.start('admin');
		await r.wait(2500);
		for (const name of [
			'Statistics',
			'Users',
			'Organizations',
			'AI usage',
			'Compile workers',
			'Plans',
			'Audit log'
		]) {
			const link = page.getByRole('link', { name, exact: true }).first();
			if (!(await link.count())) continue;
			await r.click(link);
			await r.wait(2200);
			if (name === 'Users') {
				const search = page.getByRole('searchbox', { name: 'Search users' });
				await r.click(search);
				await r.type('demo.ada', 60);
				await r.wait(1200);
				await r.click(page.getByRole('link', { name: /ada/i }).first());
				await r.wait(2200);
				const grant = page.getByRole('button', { name: 'Grant a plan' });
				if (await grant.count()) {
					await r.click(grant);
					await r.wait(500);
					await page.getByLabel('Plan', { exact: true }).selectOption('pro');
					await r.click(page.getByLabel('Reason', { exact: true }));
					await r.type('Demo account', 50);
					await r.click(page.getByRole('button', { name: 'Grant plan' }));
					await r.wait(2600);
				}
			}
		}
		await r.stop();
	}
};

const names = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(SCENES);
const failed = [];
for (const name of names) {
	const t = Date.now();
	try {
		await SCENES[name]();
		console.log(`✓ ${name} (${((Date.now() - t) / 1000).toFixed(0)} s)`);
	} catch (e) {
		failed.push(name);
		console.log(`✗ ${name}: ${e.message.split('\n')[0]}`);
		for (const [k, p] of Object.entries(contexts)) {
			await p
				.screenshot({ path: `${process.env.TMPDIR ?? '/tmp'}/fail-${name}-${k}.png` })
				.catch(() => {});
			await p.keyboard.press('Escape').catch(() => {});
		}
	}
}
await browser.close();
if (failed.length) {
	console.log(`failed: ${failed.join(' ')}`);
	process.exit(1);
}
