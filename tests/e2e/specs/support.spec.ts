import { readdirSync, readFileSync } from 'node:fs';

import { expect, type Page, test } from '@playwright/test';

import { MAIL_DIR, newProject, signIn, someone, watchConsole } from './helpers';

// Customer support: a user asks for help from the app, an operator answers
// from the admin inbox (with an internal note the user never sees), the
// user reads the answer in their account, and the operator looks at the
// app as that user, read-only. An email to support@ opens a conversation too.

const fakeResend = 'http://127.0.0.1:4501';

async function adminSignIn(page: Page, user: string) {
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Today' })).toBeVisible();
}

test('support journey', async ({ page, browser }) => {
	test.setTimeout(180_000);
	const problems = watchConsole(page);
	const nina = someone('nina');
	const subject = `Cannot compile ${nina}`;

	// Nina asks from the app.
	const userContext = await browser.newContext();
	const userPage = await userContext.newPage();
	await signIn(userPage, nina);
	await newProject(userPage, 'Thesis');
	await userPage.goto('/projects');
	await userPage.getByRole('button', { name: 'Help and support' }).click();
	await userPage.getByLabel('Subject').fill(subject);
	await userPage.getByLabel('What happened?').fill('The PDF stays blank after I compile.');
	await userPage.getByRole('button', { name: 'Send', exact: true }).click();
	await userPage.getByRole('link', { name: 'See the conversation' }).click();
	await expect(userPage.getByText('The PDF stays blank after I compile.')).toBeVisible();

	// The operator finds it in the inbox.
	await adminSignIn(page, someone('ops'));
	await page.getByRole('link', { name: 'Support' }).first().click();
	await page.getByRole('searchbox', { name: 'Search conversations' }).fill(nina);
	await page.getByRole('link', { name: subject }).click();
	await expect(page.getByText('The PDF stays blank after I compile.')).toBeVisible();
	await expect(page.getByText('When they asked')).toBeVisible();

	// An internal note, then an answer.
	await page.getByRole('tab', { name: 'Internal note' }).click();
	await page.getByLabel('Internal note').fill('Probably the font cache again.');
	await page.getByRole('button', { name: 'Add note' }).click();
	await expect(page.getByText('Probably the font cache again.')).toBeVisible();
	await page.getByRole('tab', { name: 'Reply to customer' }).click();
	await page.getByLabel('Reply').fill('Thanks Nina, it is fixed now. Compile again.');
	await page.getByRole('button', { name: 'Send', exact: true }).click();
	await expect(page.getByText('Thanks Nina, it is fixed now.')).toBeVisible();

	// The answer was emailed and shows in her account; the note does not.
	const mails = readdirSync(MAIL_DIR).map((f) => readFileSync(`${MAIL_DIR}/${f}`, 'utf8'));
	expect(mails.some((m) => m.includes(`To: ${nina}@example.com`) && m.includes(subject))).toBe(
		true
	);
	await userPage.reload();
	await expect(userPage.getByText('Thanks Nina, it is fixed now.')).toBeVisible();
	await expect(userPage.getByText('Probably the font cache again.')).toHaveCount(0);

	// Read-only view of her account.
	await page.getByRole('button', { name: 'View as customer' }).click();
	await page.getByLabel('Reason, for the audit log').fill('Checking her blank PDF');
	await page.getByRole('button', { name: 'Start the view' }).click();
	const [view] = await Promise.all([
		page.context().waitForEvent('page'),
		page.getByRole('link', { name: /Open as/ }).click()
	]);
	await expect(view.getByRole('status').getByText('read-only')).toBeVisible({ timeout: 15_000 });
	await expect(view.getByText('Thesis')).toBeVisible();
	await view.getByRole('button', { name: 'Exit' }).click();

	// The audit log keeps the reason.
	await page.goto('/admin/audit');
	await expect(
		page.getByText(new RegExp(`Viewed the app as ${nina}.*Checking her blank PDF`))
	).toBeVisible();

	expect(problems).toEqual([]);
	await userContext.close();
});

test('an email to support opens a conversation', async ({ page, request }) => {
	const subject = `Invoice question ${Date.now()}`;
	const sent = await request.post(`${fakeResend}/_test/receive`, {
		data: {
			from: 'someone@outside.example',
			name: 'Sam Outside',
			subject,
			text: 'Can I get a VAT invoice?'
		}
	});
	expect(sent.ok()).toBeTruthy();
	await adminSignIn(page, someone('ops'));
	await page.goto('/admin/support');
	await page.getByRole('link', { name: subject }).click();
	await expect(page.getByRole('list', { name: 'Messages' })).toContainText(
		'Can I get a VAT invoice?'
	);
	await expect(page.getByText('Sam Outside').first()).toBeVisible();
});
