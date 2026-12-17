import { execFileSync } from 'node:child_process';

import { expect, type Page, test } from '@playwright/test';

import { newProject, signIn, someone } from '../specs/helpers';

// Screenshots of phase 2 of the back office: the support inbox, a
// conversation with an internal note, notes on a customer, the read-only
// view as a customer, and the Help button in the app. Demo data only:
// never point this at a real database.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/admin-support`;
const db = process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink';
const resend = 'http://127.0.0.1:4501';

function sql(query: string): string {
	return execFileSync('psql', [db, '-v', 'ON_ERROR_STOP=1', '-qAt', '-c', query], {
		encoding: 'utf8'
	}).trim();
}

async function adminSignIn(page: Page, user: string) {
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Today' })).toBeVisible();
}

async function ask(page: Page, subject: string, body: string) {
	await page.getByRole('button', { name: 'Help and support' }).click();
	await page.getByLabel('Subject').fill(subject);
	await page.getByLabel('What happened?').fill(body);
	await page.getByRole('button', { name: 'Send', exact: true }).click();
	await expect(page.getByRole('link', { name: 'See the conversation' })).toBeVisible();
}

test('admin support screenshots', async ({ page, browser, request }) => {
	test.setTimeout(300_000);
	sql('TRUNCATE support_messages, support_tickets, customer_notes, admin_view_sessions CASCADE');

	// A few customers write in, from the app and by email.
	const lea = someone('lea');
	const userContext = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const userPage = await userContext.newPage();
	await signIn(userPage, lea);
	await newProject(userPage, 'PhD thesis');
	await userPage.goto('/projects');
	await userPage.getByRole('button', { name: 'Help and support' }).click();
	await userPage.getByLabel('Subject').fill('Bibliography disappears after compiling');
	await userPage
		.getByLabel('What happened?')
		.fill(
			'Since this morning my references show as [?] in the PDF. I use biblatex with biber and refs.bib is in the project.'
		);
	await userPage.screenshot({ path: `${dir}/app-help-dialog.png` });
	await userPage.getByRole('button', { name: 'Send', exact: true }).click();
	await expect(userPage.getByRole('link', { name: 'See the conversation' })).toBeVisible();
	await userPage.screenshot({ path: `${dir}/app-help-sent.png` });

	const others = await browser.newContext();
	const tom = await others.newPage();
	await signIn(tom, someone('tom'));
	await ask(
		tom,
		'Can I add a second seat to my plan?',
		'We are two co-authors on the same thesis.'
	);
	await others.close();

	for (const mail of [
		{
			from: 'k.martin@univ-example.fr',
			name: 'Karine Martin',
			subject: 'Invoice with our VAT number',
			text: 'Hello, could you send the November invoice with our university VAT number FR12345678901? Thanks.'
		},
		{
			from: 'dev@lab-example.org',
			name: 'Paul Dupré',
			subject: 'Is there an API for batch compiles?',
			text: 'We would like to compile 200 reports overnight. Is there an API or MCP access?'
		}
	]) {
		expect((await request.post(`${resend}/_test/receive`, { data: mail })).ok()).toBeTruthy();
	}

	// The operator's inbox.
	await adminSignIn(page, someone('ops'));
	await page.screenshot({ path: `${dir}/today-customers-waiting.png` });
	await page.getByRole('link', { name: 'Support' }).first().click();
	await expect(page.getByRole('table', { name: 'Conversations' }).getByRole('row')).toHaveCount(5);
	await page.screenshot({ path: `${dir}/inbox.png` });

	// One conversation: a note for the team, then an answer.
	await page.getByRole('link', { name: 'Bibliography disappears after compiling' }).click();
	await page.getByRole('tab', { name: 'Internal note' }).click();
	await page
		.getByLabel('Internal note')
		.fill('Biber cache issue after the TeX Live update. Fixed on the worker at 14:10.');
	await page.getByRole('button', { name: 'Add note' }).click();
	await page.getByRole('tab', { name: 'Reply to customer' }).click();
	await page
		.getByLabel('Reply')
		.fill(
			'Hi Léa, thanks for the report. A cache on our side kept old bibliography data; it is cleared now. Compile once more and your references come back. Tell me if anything is still off.'
		);
	await page.getByRole('button', { name: 'Send', exact: true }).click();
	await expect(page.getByText('it is cleared now')).toBeVisible();
	await page.screenshot({ path: `${dir}/conversation.png` });

	// Notes on the customer.
	await page
		.getByRole('link', { name: new RegExp(lea, 'i') })
		.first()
		.click();
	await page.getByRole('tab', { name: 'Notes' }).click();
	await page
		.getByLabel('New note')
		.fill('PhD student, defends in March. Very responsive, reports bugs precisely.');
	await page.getByLabel('Pin to the top').check();
	await page.getByRole('button', { name: 'Add note' }).click();
	await expect(page.getByText('PhD student, defends in March.')).toBeVisible();
	await page.getByLabel('New note').fill('Offered one month of Pro after the bibliography outage.');
	await page.getByRole('button', { name: 'Add note' }).click();
	await expect(page.getByText('Offered one month of Pro')).toBeVisible();
	await page.screenshot({ path: `${dir}/customer-notes.png`, fullPage: true });
	await page.getByRole('tab', { name: 'Support' }).click();
	await page.screenshot({ path: `${dir}/customer-support-tab.png` });

	// The read-only view.
	await page.getByRole('button', { name: 'View as customer' }).click();
	await page
		.getByLabel('Reason, for the audit log')
		.fill('Check the bibliography fix on her thesis');
	await page.screenshot({ path: `${dir}/view-as-reason.png` });
	await page.getByRole('button', { name: 'Start the view' }).click();
	await expect(page.getByRole('heading', { name: 'The view is ready' })).toBeVisible();
	await page.screenshot({ path: `${dir}/view-as-ready.png` });
	const [view] = await Promise.all([
		page.context().waitForEvent('page'),
		page.getByRole('link', { name: /Open as/ }).click()
	]);
	await view.setViewportSize({ width: 1440, height: 900 });
	await expect(view.getByRole('status').getByText('read-only')).toBeVisible({ timeout: 15_000 });
	await expect(view.getByText('PhD thesis')).toBeVisible();
	await view.screenshot({ path: `${dir}/view-as-banner.png` });
	await view.getByRole('button', { name: 'Exit' }).click();

	// Léa reads the answer in her account.
	await userPage.goto('/account/support');
	await userPage.getByRole('link', { name: /Bibliography disappears/ }).click();
	await expect(userPage.getByText('it is cleared now')).toBeVisible();
	await userPage.screenshot({ path: `${dir}/app-conversation.png` });
	await userContext.close();
});
