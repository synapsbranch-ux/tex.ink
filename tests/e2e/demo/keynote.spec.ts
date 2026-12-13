import { expect, test, type Locator, type Page } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';

import {
	emailedLink,
	fakeGitHub,
	fakeLulu,
	fakeOidc,
	fakeStripe,
	fakeZotero,
	grantPlan,
	mcpTool,
	tool
} from '../specs/helpers';

// The keynote video's footage: one take through the whole product on the
// real server and compiler, with a scripted model (fake-openrouter.mjs in
// demo mode). Scene and caption marks go to demo-output/keynote/marks.json;
// demo/build-keynote.sh cuts the take into scenes and adds the title cards.

const OUT = new URL('../demo-output/keynote/', import.meta.url).pathname;

type Mark = {
	t: number;
	kind: 'scene' | 'caption' | 'zoom' | 'unzoom' | 'end' | 'close';
	text: string;
	sub?: string;
	rect?: { x: number; y: number; width: number; height: number };
};
const marks: Mark[] = [];
let t0 = 0;
const now = () => (Date.now() - t0) / 1000;
const scene = (text: string, sub = '') => marks.push({ t: now(), kind: 'scene', text, sub });
const caption = (text: string) => marks.push({ t: now(), kind: 'caption', text });
const end = () => marks.push({ t: now(), kind: 'end', text: '' });
/** The editor of the video eases the frame in on this element, until `unzoom`. */
async function zoom(target: Locator) {
	const rect = await target.boundingBox();
	if (rect) marks.push({ t: now(), kind: 'zoom', text: '', rect });
}
const unzoom = () => marks.push({ t: now(), kind: 'unzoom', text: '' });

/** A pointer drawn into the page, since screen recordings do not show one. */
const POINTER = () => {
	const install = () => {
		if (document.getElementById('demo-pointer')) return;
		const dot = document.createElement('div');
		dot.id = 'demo-pointer';
		dot.innerHTML =
			'<svg width="26" height="26" viewBox="0 0 26 26"><path d="M5 3 L5 21 L10 16.5 L13.5 24 L16.5 22.7 L13 15.3 L19.5 15.3 Z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
		dot.style.cssText =
			'position:fixed;left:0;top:0;width:26px;height:26px;z-index:2147483647;pointer-events:none;' +
			'transform:translate(-100px,-100px);filter:drop-shadow(0 2px 3px rgba(0,0,0,.3))';
		const ring = document.createElement('div');
		ring.style.cssText =
			'position:fixed;left:0;top:0;width:34px;height:34px;margin:-17px 0 0 -17px;border-radius:50%;' +
			'background:rgba(59,130,246,.28);z-index:2147483646;pointer-events:none;opacity:0;' +
			'transition:opacity .35s, transform .35s;transform:scale(.4)';
		document.documentElement.append(ring, dot);
		addEventListener(
			'mousemove',
			(e) => (dot.style.transform = `translate(${e.clientX - 5}px,${e.clientY - 3}px)`),
			true
		);
		addEventListener(
			'mousedown',
			(e) => {
				ring.style.left = `${e.clientX}px`;
				ring.style.top = `${e.clientY}px`;
				ring.style.transition = 'none';
				ring.style.opacity = '1';
				ring.style.transform = 'scale(.4)';
				requestAnimationFrame(() => {
					ring.style.transition = 'opacity .45s, transform .45s';
					ring.style.opacity = '0';
					ring.style.transform = 'scale(1.3)';
				});
			},
			true
		);
	};
	if (document.readyState === 'loading') addEventListener('DOMContentLoaded', install);
	else install();
};

let mouse = { x: 720, y: 450 };

/** Glides the pointer to the element, then clicks it. */
async function click(
	page: Page,
	target: Locator,
	opts: { modifiers?: ('ControlOrMeta' | 'Shift')[]; double?: boolean } = {}
) {
	await target.scrollIntoViewIfNeeded();
	const box = await target.boundingBox();
	if (!box) throw new Error('nothing to click');
	const x = box.x + Math.min(box.width / 2, 60);
	const y = box.y + box.height / 2;
	const steps = Math.max(12, Math.round(Math.hypot(x - mouse.x, y - mouse.y) / 18));
	await page.mouse.move(x, y, { steps });
	mouse = { x, y };
	await page.waitForTimeout(180);
	if (opts.double) await target.dblclick({ position: { x: x - box.x, y: y - box.y } });
	else await target.click({ position: { x: x - box.x, y: y - box.y }, modifiers: opts.modifiers });
}

async function hover(page: Page, target: Locator) {
	const box = await target.boundingBox();
	if (!box) return;
	const x = box.x + box.width / 2;
	const y = box.y + box.height / 2;
	await page.mouse.move(x, y, { steps: 20 });
	mouse = { x, y };
}

const type = (page: Page, text: string, delay = 45) => page.keyboard.type(text, { delay });
const editor = (page: Page) => page.getByTestId('code-editor').locator('.cm-content');
const line = (page: Page, text: string) =>
	editor(page).locator('.cm-line', { hasText: text }).first();
const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function windFarm(page: Page, path: string) {
	await page.setViewportSize({ width: 1024, height: 576 });
	await page.setContent(`<body style="margin:0"><svg width="1024" height="576" viewBox="0 0 1024 576">
		<defs>
			<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0" stop-color="#1e1b4b"/><stop offset=".45" stop-color="#9d3d6b"/>
				<stop offset=".75" stop-color="#f59e0b"/><stop offset="1" stop-color="#fde68a"/>
			</linearGradient>
			<radialGradient id="sun" cx=".5" cy=".5" r=".5">
				<stop offset="0" stop-color="#fff7d6"/><stop offset=".6" stop-color="#fcd34d"/><stop offset="1" stop-color="#fcd34d" stop-opacity="0"/>
			</radialGradient>
		</defs>
		<rect width="1024" height="576" fill="url(#sky)"/>
		<circle cx="610" cy="420" r="120" fill="url(#sun)"/>
		<path d="M0 440 Q180 400 360 430 T720 420 T1024 430 V576 H0Z" fill="#3b1f3a"/>
		<path d="M0 480 Q220 450 460 475 T1024 470 V576 H0Z" fill="#1f1029"/>
		${[
			[150, 300, 1],
			[330, 250, 1.25],
			[520, 330, 0.85],
			[760, 270, 1.1],
			[900, 340, 0.75]
		]
			.map(
				([x, y, s]) => `<g transform="translate(${x} ${y}) scale(${s})" fill="#140b1d">
				<path d="M-4 0 L4 0 L7 200 L-7 200Z"/>
				<circle r="7"/>
				<path d="M0 -3 L-6 -110 L4 -110 L3 -3Z"/>
				<path d="M0 -3 L-6 -110 L4 -110 L3 -3Z" transform="rotate(120)"/>
				<path d="M0 -3 L-6 -110 L4 -110 L3 -3Z" transform="rotate(240)"/>
			</g>`
			)
			.join('')}
	</svg></body>`);
	await page.screenshot({ path });
}

test('TexInk keynote footage', async ({ page, context, browser, request }) => {
	test.setTimeout(900_000);
	mkdirSync(OUT, { recursive: true });
	const image = '/tmp/texink-demo-windfarm.png';
	{
		const scratch = await browser.newPage();
		await windFarm(scratch, image);
		await scratch.close();
	}
	await fakeGitHub.reset();
	await fakeZotero.reset();
	await fetch(`${fakeStripe}/_test/reset`, { method: 'POST' });
	await fetch(`${fakeLulu}/_test/reset`, { method: 'POST' });
	await context.addInitScript(POINTER);
	t0 = Date.now();
	const user = `sami${Date.now().toString(36)}`;
	const coauthor = `lea${Date.now().toString(36)}`;

	// Signing in happens before the first scene and is cut.
	await page.goto('/projects');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	grantPlan(user, 'pro');
	for (const name of ['Lab report: turbine blade loads', 'ICML workshop paper', 'Reading notes']) {
		await page.goto('/projects');
		await page.getByRole('button', { name: 'New project' }).click();
		await page.getByRole('menuitem', { name: 'Blank project' }).click();
		await page.getByRole('dialog').getByLabel('Name').fill(name);
		await page.getByRole('button', { name: 'Create' }).click();
		await expect(editor(page)).toContainText('\\documentclass');
		if (name.startsWith('Lab report')) {
			// A report long enough to bind as a book (printed later).
			await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');
			await line(page, '\\begin{document}').click();
			await page.keyboard.press('Home');
			await page.keyboard.insertText('\\usepackage{lipsum}\n');
			await line(page, '\\end{document}').click();
			await page.keyboard.press('Home');
			await page.keyboard.insertText('\\lipsum[1-150]\n');
			await page.getByRole('button', { name: 'Compile', exact: true }).click();
			await expect(page.getByTestId('compile-status')).toHaveText('Compiled', {
				timeout: 90_000
			});
		}
	}
	await page.goto('/projects');
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await pause(800);

	// ---------------------------------------------------------------- start
	scene('A new project in seconds', 'Blank, from a template, or a zip you already have.');
	await pause(1200);
	await click(page, page.getByRole('button', { name: 'New project' }));
	await pause(600);
	await click(page, page.getByRole('menuitem', { name: 'From a template' }));
	const gallery = page.getByRole('dialog');
	await expect(gallery.getByTestId('template-card').first()).toBeVisible();
	caption('Theses, papers, CVs, slides and letters, ready to fill in.');
	await pause(1800);
	await click(page, gallery.getByTestId('template-card').filter({ hasText: 'Thesis' }).first());
	await expect(gallery.getByTestId('template-preview')).toBeVisible();
	await pause(2200);
	await page.keyboard.press('Escape');
	await pause(600);
	await click(page, page.getByRole('button', { name: 'New project' }));
	await pause(700);
	await click(page, page.getByRole('menuitem', { name: 'Blank project' }));
	await pause(500);
	await page.getByRole('dialog').getByLabel('Name').click();
	await page.keyboard.press('ControlOrMeta+A');
	await type(page, 'Wind power forecasting', 55);
	await pause(500);
	await click(page, page.getByRole('button', { name: 'Create' }));
	await expect(editor(page)).toContainText('\\documentclass');
	await expect(page.getByTestId('code-editor').locator('.cm-content')).toHaveAttribute(
		'aria-readonly',
		'false'
	);
	const projectUrl = page.url();
	const projectId = new URL(projectUrl).pathname.split('/').pop() ?? '';
	caption('Files, source and PDF side by side.');
	await pause(2200);

	// --------------------------------------------------------------- writing
	scene(
		'Write LaTeX, with help',
		'Commands, environments and every TeX Live package complete as you type.'
	);
	await click(page, line(page, '\\usepackage[utf8]{inputenc}'));
	await page.keyboard.press('End');
	await page.keyboard.press('Enter');
	caption('Package names come from the full TeX Live catalog.');
	await type(page, '\\usepackage{amsm');
	await pause(1400);
	await page.keyboard.press('Enter');
	await pause(900);
	await click(page, line(page, '\\section{Introduction}'));
	await page.keyboard.press('End');
	await page.keyboard.press('Enter');
	await page.keyboard.press('Enter');
	caption('Sections, environments, references: just start typing.');
	await type(page, '\\subsec');
	await pause(900);
	await page.keyboard.press('Enter');
	await type(page, 'Our approach');
	await page.keyboard.press('End');
	await page.keyboard.press('Enter');
	await type(page, 'Our model is pretty good at guessing how much power we get.', 32);
	await page.keyboard.press('Enter');
	caption('Formatting from the toolbar, or with the usual shortcuts.');
	await type(page, 'It forecasts the output ', 32);
	const bold = page
		.getByRole('toolbar', { name: 'Formatting' })
		.getByRole('button', { name: 'Bold', exact: true });
	if (await bold.isVisible()) await click(page, bold);
	else await tool(page, 'Bold');
	await type(page, 'a full day ahead', 40);
	await page.keyboard.press('ArrowRight');
	await type(page, ', hour by hour.', 40);
	await pause(1400);

	// --------------------------------------------------------------- compile
	scene(
		'Compile in a sandbox',
		'Every build runs isolated, with no network. The PDF appears in seconds.'
	);
	await click(page, page.getByRole('button', { name: 'Compile', exact: true }));
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible();
	await pause(600);
	await zoom(page.getByTestId('pdf-viewer').locator('canvas').first());
	await pause(2800);
	unzoom();
	await pause(900);
	caption('Ctrl+click a line to find it in the PDF.');
	await click(page, line(page, 'full day ahead'), { modifiers: ['ControlOrMeta'] });
	await expect(page.getByTestId('pdf-highlight').first()).toBeVisible();
	await pause(400);
	await zoom(page.getByTestId('pdf-highlight').first());
	await pause(2400);
	unzoom();
	await pause(900);

	// ---------------------------------------------------------------- agent
	scene(
		'An agent that writes with you',
		'Ask for a section. Watch it write, check the packages and compile.'
	);
	await click(page, page.getByRole('button', { name: 'Assistant', exact: true }));
	const assistant = page.getByTestId('assistant');
	await expect(assistant.getByRole('button', { name: 'Mode: Agent' })).toBeVisible();
	await pause(800);
	await click(page, assistant.getByLabel('Message to the assistant'));
	await type(page, 'Write the introduction of my thesis on wind power forecasting', 38);
	await pause(500);
	await page.keyboard.press('Enter');
	caption('It reads the file, looks up the packages it needs, then writes in place.');
	const answer = assistant.getByTestId('assistant-answer').last();
	await pause(1500);
	await zoom(page.getByTestId('code-editor'));
	await expect(answer.getByTestId('assistant-text')).toContainText('compiles without errors', {
		timeout: 120_000
	});
	await pause(800);
	unzoom();
	await pause(900);
	caption('Every step is listed. Every turn can be undone in one click.');
	await zoom(assistant);
	await hover(page, answer.getByTestId('assistant-changes').getByRole('button', { name: 'Undo' }));
	await pause(2600);
	unzoom();
	await pause(800);
	await click(page, page.getByRole('button', { name: 'Compile', exact: true }));
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });
	await pause(500);
	await zoom(page.getByTestId('pdf-viewer').locator('canvas').first());
	await pause(2800);
	unzoom();
	await pause(900);
	await click(page, page.getByRole('button', { name: 'Assistant', exact: true }));
	await pause(600);

	// -------------------------------------------------------------- rephrase
	scene('Better sentences, on demand', 'Select text, and rephrase, shorten or translate it.');
	const sentence = line(page, 'pretty good at guessing');
	await click(page, sentence);
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+End');
	await pause(700);
	await click(page, page.getByRole('button', { name: 'AI', exact: true }));
	await pause(500);
	await click(page, page.getByRole('menuitem', { name: 'Rephrase selection' }));
	const ai = page.getByTestId('ai-dialog');
	await expect(ai.getByTestId('ai-result')).toContainText('high accuracy', { timeout: 30_000 });
	caption('Nothing changes until you accept.');
	await zoom(ai);
	await pause(2600);
	unzoom();
	await pause(700);
	await click(page, ai.getByRole('button', { name: 'Accept' }));
	await pause(1600);

	// --------------------------------------------------------------- figures
	scene(
		'Figures from a sentence',
		'Describe a chart. TexInk draws it in TikZ and previews it before you insert.'
	);
	await click(page, line(page, '\\end{document}'));
	await page.keyboard.press('Home');
	await click(page, page.getByRole('button', { name: 'AI', exact: true }));
	await pause(400);
	await click(page, page.getByRole('menuitem', { name: 'Draw a figure…' }));
	const figure = page.getByTestId('figure-dialog');
	await click(page, figure.getByLabel('Describe the figure'));
	await type(page, 'Measured and forecast wind power over 24 hours', 40);
	await pause(400);
	await click(page, figure.getByRole('button', { name: 'Draw' }));
	await expect(figure.getByTestId('figure-preview')).toBeVisible({ timeout: 120_000 });
	caption('Previewed in the sandbox. Ask for changes in plain words.');
	await pause(700);
	await zoom(figure);
	await pause(2600);
	unzoom();
	await pause(800);
	await click(page, figure.getByLabel('What should change?'));
	await type(page, 'Make the measured line teal', 40);
	await click(page, figure.getByRole('button', { name: 'Change it' }));
	await expect(figure.getByTestId('figure-code')).toContainText('teal', { timeout: 120_000 });
	await expect(figure.getByTestId('figure-code')).toContainText('Hour of the day');
	await expect(figure.getByTestId('figure-preview')).toBeVisible({ timeout: 120_000 });
	await pause(2400);
	await click(page, figure.getByRole('button', { name: 'Insert' }));
	await pause(800);

	// ---------------------------------------------------------------- images
	scene('Images, too', 'Generate an illustration and it lands in your project, ready to include.');
	await click(page, page.getByRole('button', { name: 'AI', exact: true }));
	await pause(400);
	await click(page, page.getByRole('menuitem', { name: 'Generate an image…' }));
	await click(page, figure.getByLabel('Describe the image'));
	await type(page, 'A wind farm at sunset', 45);
	await figure.getByLabel('Shape').selectOption('16:9');
	await pause(300);
	await click(page, figure.getByRole('button', { name: 'Generate' }));
	await expect(figure.getByTestId('image-preview')).toBeVisible({ timeout: 60_000 });
	await pause(500);
	await zoom(figure);
	await pause(2600);
	unzoom();
	await pause(800);
	await click(page, figure.getByRole('button', { name: 'Insert' }));
	await pause(600);
	await click(page, page.getByRole('button', { name: 'Compile', exact: true }));
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });
	caption('Figure and picture, compiled.');
	const pdf = page.getByTestId('pdf-viewer');
	await pdf.hover();
	for (let i = 0; i < 10; i++) {
		await page.mouse.wheel(0, 140);
		await pause(120);
	}
	await pause(600);
	await zoom(pdf);
	await pause(2800);
	unzoom();
	await pause(900);

	// ----------------------------------------------------------------- share
	scene('Share it', 'Invite co-authors by email, or share a link to read, edit or view publicly.');
	await click(page, page.getByRole('button', { name: 'Share', exact: true }));
	const share = page.getByTestId('share-dialog');
	await expect(share.getByTestId('member-row').first()).toBeVisible();
	await pause(600);
	await click(page, share.getByTestId('invite-email'));
	await type(page, `${coauthor}@example.com`, 35);
	await pause(400);
	await share.getByTestId('invite-role').selectOption('editor');
	await pause(300);
	await click(page, share.getByTestId('invite-submit'));
	await expect(share.getByTestId('invitation-row').first()).toBeVisible();
	caption('Each person gets the access you choose: view, comment or edit.');
	await pause(2200);
	await click(page, share.getByRole('tab', { name: 'Links' }));
	await pause(800);
	await click(page, share.getByTestId('link-public').getByRole('switch'));
	await expect(share.getByTestId('link-url-public')).toBeVisible();
	await pause(2000);
	await page.keyboard.press('Escape');
	await pause(500);

	// ---------------------------------------------------------- collaborate
	scene(
		'Write together, live',
		'Co-authors type in the same document, with comments right on the text.'
	);
	const other = await browser.newContext({ baseURL: page.url().split('/project/')[0] });
	const lea = await other.newPage();
	await lea.goto(emailedLink(`${coauthor}@example.com`, '/invite/'));
	await lea.getByRole('button', { name: 'Sign in', exact: true }).click();
	await lea.getByLabel('User').fill(coauthor);
	await lea.getByRole('button', { name: 'Continue' }).click();
	await lea.getByTestId('join-card').getByTestId('join-button').click();
	await expect(lea).toHaveURL(/\/project\//, { timeout: 30_000 });
	await expect(editor(lea)).toHaveAttribute('aria-readonly', 'false', { timeout: 30_000 });
	await pause(1200);
	caption('Lea joins: her cursor and edits appear as she types.');
	await line(lea, '\\subsection{Our approach}').click();
	await lea.keyboard.press('Home');
	await lea.keyboard.press('ArrowUp');
	await lea.keyboard.type('\nWe compare our forecasts with those of the grid operator.', {
		delay: 70
	});
	await pause(1600);
	caption('Select text and leave a comment for your co-authors.');
	await click(page, line(page, 'compare our forecasts'));
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+End');
	await click(page, page.getByRole('button', { name: 'Add comment' }));
	const draft = page.getByTestId('comment-draft');
	await click(page, draft.getByLabel('New comment'));
	await type(page, 'Which operator? Let us cite their 2025 report.', 40);
	await click(page, draft.getByRole('button', { name: 'Comment', exact: true }));
	await pause(2600);
	await other.close();

	// --------------------------------------------------------------- history
	scene('Every version, kept', 'Label a version, compare it with now, restore a file.');
	await click(page, page.getByRole('tab', { name: 'History' }));
	const history = page.getByTestId('history-panel');
	await pause(1000);
	await click(page, history.getByRole('button', { name: 'Label the current version' }));
	await history.getByLabel('Version label').click();
	await type(page, 'Draft for supervisor', 45);
	await click(page, history.getByRole('button', { name: 'Save' }));
	await pause(1200);
	await click(page, history.getByTestId('history-version').last());
	const view = page.getByTestId('history-view');
	await expect(view).toBeVisible();
	await pause(1200);
	await click(page, view.getByRole('button', { name: 'Vs. now' })).catch(() => {});
	caption('See exactly what changed between versions.');
	await pause(2600);
	await click(page, view.getByRole('button', { name: 'Close history' }));
	await pause(600);

	// ---------------------------------------------------------------- github
	scene('GitHub, built in', 'Link a repository, then pull and push with a click.');
	await click(page, page.getByRole('tab', { name: 'GitHub' }));
	const git = page.getByTestId('git-panel');
	await click(page, git.getByRole('button', { name: 'Connect GitHub' }));
	await expect(git.getByLabel('Repository')).toBeVisible({ timeout: 30_000 });
	await pause(800);
	await git.getByLabel('Repository').selectOption({ label: 'octo-writer/thesis' });
	await pause(600);
	await click(page, git.getByRole('button', { name: 'Link repository' }));
	await expect(git.getByTestId('git-repo')).toHaveText('octo-writer/thesis');
	await pause(1200);
	await click(page, git.getByRole('button', { name: /^Pull \d+ from GitHub/ }));
	await expect(git.getByTestId('git-notice')).toContainText('Pulled');
	await pause(1000);
	await click(page, git.getByLabel('Commit message'));
	await type(page, 'Introduction and first figure', 45);
	await click(page, git.getByRole('button', { name: /^Push \d+ change/ }));
	await expect(git.getByTestId('git-notice')).toContainText('Pushed');
	caption('Your thesis, versioned on GitHub.');
	await pause(2400);

	// ------------------------------------------------------------------- mcp
	scene('Bring your own AI', 'Connect Claude or any MCP client. Its edits arrive as suggestions.');
	await page.goto('/account/tokens');
	await pause(900);
	await click(page, page.getByLabel('Name'));
	await type(page, 'Claude', 60);
	await page.getByLabel('Access').selectOption('write');
	await click(page, page.getByRole('button', { name: 'Create token' }));
	await expect(page.getByTestId('mcp-help')).toBeVisible();
	const token = (await page.getByTestId('new-token').textContent())?.trim() ?? '';
	await hover(page, page.getByTestId('mcp-help'));
	await zoom(page.getByTestId('mcp-help'));
	await pause(3000);
	unzoom();
	await pause(800);
	await mcpTool(request, token, 'suggest_edit', {
		project_id: projectId,
		path: 'main.tex',
		old_text: '\\section{Introduction}',
		new_text: '\\section{Introduction}\\label{sec:intro}'
	});
	await page.goto(projectUrl);
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false', { timeout: 30_000 });
	caption('A suggestion from Claude, waiting for your review.');
	await click(page, page.getByRole('tab', { name: /Review/ }));
	await pause(1800);
	const suggestion = page.getByTestId('review-panel').getByTestId('suggestion').first();
	await click(page, suggestion.getByRole('button', { name: 'Accept' }));
	await pause(1800);

	// ---------------------------------------------------------------- zotero
	scene('Cite from Zotero', 'Your library stays in sync as a .bib file. Search it and cite.');
	await click(page, line(page, 'hour by hour'));
	await page.keyboard.press('End');
	await tool(page, 'Citation');
	const cite = page.getByTestId('cite-dialog');
	await pause(900);
	await click(page, cite.getByRole('button', { name: 'Connect Zotero' }));
	const linkForm = page.getByTestId('zotero-link-form');
	await expect(linkForm.getByLabel('Collection').locator('option')).toHaveCount(3, {
		timeout: 30_000
	});
	await pause(900);
	await linkForm.getByLabel('Collection').selectOption({ label: 'Thesis' });
	await pause(700);
	await click(page, linkForm.getByRole('button', { name: 'Link and sync' }));
	await expect(cite.getByTestId('zotero-status')).toContainText('in zotero.bib');
	caption('Keys never change, even when you rename an item in Zotero.');
	await pause(1200);
	await click(page, cite.getByLabel('Search references'));
	await type(page, 'literate', 70);
	const found = cite.getByTestId('cite-zotero-results');
	await expect(found).toContainText('Literate Programming');
	await pause(900);
	await click(page, found.getByRole('button', { name: /Literate Programming/ }));
	await pause(700);
	const bibHint = cite.getByTestId('cite-bib-hint');
	if (await bibHint.isVisible()) await click(page, bibHint.getByRole('button'));
	await pause(600);
	await click(page, cite.getByTestId('cite-insert'));
	await expect(editor(page)).toContainText('\\cite{knuth1984}');
	await zoom(line(page, '\\cite{knuth1984}'));
	await pause(2400);
	unzoom();
	await pause(700);

	// ---------------------------------------------------------------- models
	scene('Your models, your key', 'Pick the model for each job, or bring your own OpenRouter key.');
	await page.goto('/account/ai');
	await expect(page.getByTestId('ai-models')).toBeVisible();
	await pause(1000);
	await click(page, page.getByTestId('model-picker-agent'));
	await pause(1600);
	const opus = page.getByTestId('model-option').filter({ hasText: 'Claude Opus' }).first();
	await hover(page, opus);
	await pause(600);
	await click(page, opus);
	await pause(800);
	await click(page, page.getByTestId('model-picker-image'));
	await pause(1400);
	await click(page, page.getByTestId('model-option').filter({ hasText: 'Nano Banana Pro' }));
	await pause(900);
	const keyCard = page.getByTestId('ai-key');
	await keyCard.scrollIntoViewIfNeeded();
	await click(page, keyCard.getByLabel('OpenRouter key'));
	await type(page, 'sk-or-v1-3f9a0c2b7e1d4a8f9b6c5d2e1f0a7c1d', 18);
	await click(page, keyCard.getByRole('button', { name: 'Check and save' }));
	await expect(page.getByRole('status')).toContainText('OpenRouter accepted the key');
	caption('With your own key, AI is paid by you, and any model is one click away.');
	await zoom(keyCard);
	await pause(2600);
	unzoom();
	await pause(600);

	// ----------------------------------------------------------------- print
	scene('Print it. As a real book.', 'Hardcover or paperback, your cover, delivered to your door.');
	await page.goto('/projects');
	await click(page, page.getByText('Lab report: turbine blade loads').first());
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible({
		timeout: 30_000
	});
	await pause(1000);
	await click(page, page.getByRole('button', { name: 'Print', exact: true }));
	const print = page.getByTestId('print-dialog');
	await pause(1200);
	await click(page, print.getByRole('radio', { name: /Hardcover book/ }));
	await pause(500);
	await click(page, print.getByRole('button', { name: 'One copy more' }));
	await pause(400);
	await click(page, print.getByRole('radio', { name: /Standard colour/ }));
	await pause(700);
	await click(page, print.getByRole('button', { name: 'Continue to cover' }));
	await expect(print.getByTestId('figure-preview')).toBeVisible({ timeout: 60_000 });
	await pause(900);
	await click(page, print.getByRole('radio', { name: 'Crimson' }));
	await click(page, print.getByLabel('Subtitle'));
	await type(page, 'Field measurements, 2026', 45);
	await click(page, print.getByRole('button', { name: 'Update preview' }));
	await expect(print.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });
	caption('The cover is typeset for your exact page count: back, spine and front.');
	await pause(600);
	await zoom(print.getByTestId('figure-preview'));
	await pause(2800);
	unzoom();
	await pause(500);
	await click(page, print.getByRole('button', { name: 'Continue to delivery' }));
	await pause(500);
	await click(page, print.getByLabel('Address', { exact: true }));
	await type(page, '8 rue des Lilas', 30);
	await click(page, print.getByLabel('City'));
	await type(page, 'Lyon', 40);
	await click(page, print.getByLabel('Postcode'));
	await type(page, '69003', 40);
	await click(page, print.getByLabel('Country code'));
	await type(page, 'FR', 60);
	await click(page, print.getByLabel('Phone'));
	await type(page, '+33 4 72 00 00 00', 25);
	await print.getByLabel('Phone').blur();
	await click(page, print.getByRole('radio', { name: /Ground/ }));
	await expect(print.getByTestId('print-total')).toBeVisible();
	caption('The full price, shipping included, before you pay.');
	await zoom(page.getByRole('complementary', { name: 'Order summary' }));
	await pause(2400);
	unzoom();
	await click(page, print.getByRole('button', { name: /^Pay \$/ }));
	await expect(page).toHaveURL(/4499\/pay\//);
	caption('Payment by Stripe.');
	await pause(1500);
	await click(page, page.getByRole('button', { name: 'Pay' }));
	const ordered = page.getByTestId('print-order').first();
	await expect(ordered.getByTestId('order-status')).toHaveText('With the printer', {
		timeout: 30_000
	});
	caption('Follow it from the printer to your door.');
	await pause(2200);
	const orderId = new URL(page.url()).searchParams.get('order');
	const printJobs = (await (await fetch(`${fakeLulu}/_test/jobs`)).json()) as {
		id: number;
		external_id: string;
	}[];
	const printJob = printJobs.find((j) => j.external_id === orderId);
	for (const status of ['IN_PRODUCTION', 'SHIPPED']) {
		await fetch(`${fakeLulu}/_test/advance`, {
			method: 'POST',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify({ id: printJob?.id, status })
		});
		await expect(ordered.getByTestId('order-status')).toHaveText(
			status === 'SHIPPED' ? 'Shipped' : 'Printing',
			{ timeout: 30_000 }
		);
		await pause(1400);
	}
	await zoom(ordered);
	await pause(2200);
	unzoom();
	await click(page, page.getByRole('button', { name: /^Notifications/ }).first());
	caption('And a notification when it ships.');
	await pause(2600);
	await page.keyboard.press('Escape');
	await page.goto(projectUrl);
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false', { timeout: 30_000 });
	await pause(500);

	// ---------------------------------------------------------------- public
	scene('Publish a read-only page', 'Anyone with the link can read the source and the PDF.');
	await click(page, page.getByRole('button', { name: 'Share', exact: true }));
	await click(page, share.getByRole('tab', { name: 'Links' }));
	await pause(600);
	const publicUrl = await share.getByTestId('link-url-public').inputValue();
	await page.keyboard.press('Escape');
	await page.goto(publicUrl);
	await expect(page.getByTestId('pdf-viewer').locator('canvas').first()).toBeVisible({
		timeout: 30_000
	});
	await pause(3200);

	// ----------------------------------------------------------------- teams
	await page.goto('/teams');
	await expect(page.getByRole('button', { name: 'New team' })).toBeVisible();
	await pause(500);
	scene('Teams', 'One plan for the whole lab: shared projects, templates and seats.');
	await click(page, page.getByRole('button', { name: 'New team' }));
	await page.getByLabel('Team name').click();
	await type(page, 'Physics Lab', 60);
	await pause(400);
	await click(page, page.getByRole('button', { name: 'Create team' }));
	await expect(page.getByTestId('team-upgrade')).toBeVisible();
	const teamId = page.url().split('/teams/')[1]!.split('?')[0]!;
	await pause(1400);
	await click(page, page.getByRole('button', { name: 'Start for 1 seat' }));
	await click(page, page.getByRole('button', { name: 'Subscribe' }));
	await expect(page.getByTestId('team-plan')).toContainText('Team plan', { timeout: 30_000 });
	caption('Seats follow the team: invite someone and billing keeps up.');
	await page.getByLabel('Invite by email').click();
	await type(page, `${coauthor}@example.com`, 40);
	await click(page, page.getByRole('button', { name: 'Invite', exact: true }));
	await expect(page.getByText(`Invitation sent to ${coauthor}@example.com.`)).toBeVisible();
	{
		const ctx = await browser.newContext();
		const p = await ctx.newPage();
		await p.goto('/projects');
		await p.getByRole('button', { name: 'Sign in', exact: true }).click();
		await p.getByLabel('User').fill(coauthor);
		await p.getByRole('button', { name: 'Continue' }).click();
		await expect(p.getByRole('heading', { name: 'Projects' })).toBeVisible();
		await p.goto(emailedLink(`${coauthor}@example.com`, '/team-invite/'));
		await p.getByTestId('join-button').click();
		await expect(p).toHaveURL(/\/teams\//);
		await ctx.close();
	}
	await page.reload();
	await expect(page.getByTestId('team-member')).toHaveCount(2);
	await pause(2200);

	// --------------------------------------------------------- company sign-in
	scene(
		'Your university’s sign-in',
		'Verify your email domain, connect your login, and people join on their own.'
	);
	await click(page, page.getByRole('tab', { name: 'Settings' }));
	const domains = page.getByTestId('team-domains');
	await domains.scrollIntoViewIfNeeded();
	const domain = `univ-lyon${Date.now().toString(36)}.fr`;
	await domains.getByLabel('Domain').click();
	await type(page, domain, 45);
	await click(page, domains.getByRole('button', { name: 'Add domain' }));
	const domainRow = domains.getByTestId('team-domain');
	await expect(domainRow).toContainText('Not verified yet');
	caption('Add one DNS record to prove the domain is yours.');
	await pause(2200);
	const recordName = await domainRow.locator('dd').nth(0).getAttribute('title');
	const recordValue = await domainRow.locator('dd').nth(1).getAttribute('title');
	await page.request.post(`${fakeOidc}/_test/txt`, {
		data: { name: recordName, value: recordValue }
	});
	await click(page, domainRow.getByRole('button', { name: 'Verify' }));
	await expect(domainRow).toContainText('Verified');
	await pause(1200);
	const sso = page.getByTestId('team-sso');
	await sso.scrollIntoViewIfNeeded();
	await pause(400);
	await zoom(sso);
	await sso.getByLabel('Button name').click();
	await type(page, 'Université de Lyon', 45);
	await sso.getByLabel('Issuer').fill('https://login.univ-lyon.fr');
	await sso.getByLabel('Client ID').fill('texink');
	await sso.getByLabel('Client secret').fill('secret-value');
	await pause(500);
	await click(page, sso.getByRole('button', { name: 'Connect' }));
	await expect(sso.getByRole('button', { name: 'Disconnect' })).toBeVisible();
	caption('Students sign in with their university account.');
	await pause(2200);
	unzoom();

	// ------------------------------------------------------------- team audit
	scene(
		'Every change, on the record',
		'Invitations, roles, sharing and billing in one audit trail.'
	);
	const activity = page.getByTestId('team-activity');
	await activity.scrollIntoViewIfNeeded();
	await pause(500);
	await zoom(activity);
	await pause(3200);
	unzoom();
	await pause(600);

	// ------------------------------------------------------------------ admin
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(`ops${Date.now().toString(36)}`);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible({ timeout: 30_000 });
	await pause(1200);
	scene(
		'Run it yourself',
		'An admin console for the people who run TexInk, behind two-step sign-in.'
	);
	await pause(2400);
	caption('Users, projects, AI spend and compile workers, live.');
	await click(page, page.getByRole('link', { name: 'Users', exact: true }));
	await page.getByRole('searchbox', { name: 'Search users' }).click();
	await type(page, user, 60);
	await pause(1200);
	await click(page, page.getByRole('link', { name: new RegExp(user, 'i') }).first());
	await pause(2400);
	await click(page, page.getByRole('link', { name: 'Compile workers' }));
	await pause(2200);
	await click(page, page.getByRole('link', { name: 'Audit log' }));
	caption('Every admin action is logged, and exports to a spreadsheet.');
	await pause(2400);
	void teamId;
	end();

	// ---------------------------------------------------------------- mobile
	const phone = await browser.newContext({
		baseURL: projectUrl.split('/project/')[0],
		viewport: { width: 390, height: 844 },
		deviceScaleFactor: 1,
		isMobile: true,
		hasTouch: true,
		recordVideo: { dir: OUT, size: { width: 390, height: 844 } }
	});
	const mobile = await phone.newPage();
	const m0 = Date.now();
	await mobile.goto('/projects');
	await mobile.getByRole('button', { name: 'Sign in', exact: true }).click();
	await mobile.getByLabel('User').fill(user);
	await mobile.getByRole('button', { name: 'Continue' }).click();
	await expect(mobile.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await mobile.goto(projectUrl);
	await expect(editor(mobile)).toBeVisible({ timeout: 30_000 });
	await mobile.waitForTimeout(800);
	const mobileMarks = [{ t: (Date.now() - m0) / 1000, text: 'start' }];
	await mobile.waitForTimeout(2200);
	const nav = mobile.getByRole('navigation', { name: 'Panels' });
	for (const name of ['PDF', 'Files', 'Assistant', 'Write']) {
		await nav.getByRole('button', { name, exact: true }).tap();
		await mobile.waitForTimeout(2200);
	}
	mobileMarks.push({ t: (Date.now() - m0) / 1000, text: 'end' });
	const mobileVideo = mobile.video();
	await phone.close();

	marks.push({ t: now(), kind: 'close', text: '' });
	await page.close();
	const main = page.video();
	writeFileSync(
		`${OUT}marks.json`,
		JSON.stringify(
			{
				main: main ? await main.path() : null,
				mobile: mobileVideo ? await mobileVideo.path() : null,
				marks,
				mobileMarks
			},
			null,
			2
		)
	);
});
