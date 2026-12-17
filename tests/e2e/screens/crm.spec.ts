import { execFileSync } from 'node:child_process';

import { type Browser, expect, type Page, test } from '@playwright/test';

import { fakeStripe, signIn, someone } from '../specs/helpers';

// Screenshots of phase 3 of the back office: segments, a campaign,
// automatic emails, feedback (NPS and cancel reasons), a customer's
// relationship tab, and the customer side (cancel offer, NPS question,
// email choices). Demo data only: this hides every other account, so never
// point it at a real database.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/admin-crm`;
const db = process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink';

function sql(query: string): string {
	return execFileSync('psql', [db, '-v', 'ON_ERROR_STOP=1', '-qAt', '-c', query], {
		encoding: 'utf8'
	}).trim();
}

const PEOPLE = [
	// name, email, plan, activity days ago, health, news, cancelling
	['Ada Martin', 'ada.martin@univ-lyon.example', 'pro', 1, 92, true, false],
	['Lucas Bernard', 'lucas.bernard@inria.example', 'max', 2, 85, true, false],
	['Chloé Dubois', 'chloe.dubois@gmail.example', 'pro', 38, 20, false, false],
	['Hugo Laurent', 'hugo.laurent@ens.example', 'pro', 16, 35, true, true],
	['Emma Petit', 'emma.petit@sorbonne.example', 'free', 3, 78, true, false],
	['Noah Moreau', 'noah.moreau@cnrs.example', 'max', 9, 55, false, false],
	['Léa Fontaine', 'lea.fontaine@epfl.example', 'free', 60, 15, false, false],
	['Jules Girard', 'jules.girard@polytechnique.example', 'pro', 0, 97, true, false]
] as const;

const FACTORS: Record<number, string> = {
	20: '[{"factor":"Inactive for over 30 days","points":-40},{"factor":"A payment is failing","points":-30},{"factor":"Gave a low NPS score","points":-15}]',
	35: '[{"factor":"Inactive for over 14 days","points":-25},{"factor":"Plan ends at the end of the period","points":-25},{"factor":"Waiting on support for over 2 days","points":-10}]',
	15: '[{"factor":"Inactive for over 30 days","points":-40},{"factor":"Uses the app half as often as before","points":-15},{"factor":"Most compiles fail","points":-15},{"factor":"Gave a low NPS score","points":-15}]',
	55: '[{"factor":"Inactive for over 7 days","points":-10},{"factor":"Uses the app half as often as before","points":-15},{"factor":"Most compiles fail","points":-15}]',
	78: '[{"factor":"Uses the app half as often as before","points":-15}]',
	85: '[{"factor":"Inactive for over 7 days","points":-10},{"factor":"Gave a high NPS score","points":5}]'
};

async function newUser(browser: Browser, user: string): Promise<Page> {
	const ctx = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const page = await ctx.newPage();
	await signIn(page, user);
	return page;
}

function seed(ids: string[]) {
	const q = (s: string) => `'${s.replace(/'/g, "''")}'`;
	PEOPLE.forEach(([name, email, plan, active, score, news, cancelling], i) => {
		const id = q(ids[i]!);
		const level = score >= 70 ? 'good' : score >= 40 ? 'watch' : 'risk';
		sql(`UPDATE users SET display_name = ${q(name)}, email = ${q(email)},
			created_at = now() - interval '${120 + i * 17} days' WHERE id = ${id}`);
		if (plan !== 'free')
			sql(`INSERT INTO subscriptions (id, workspace_id, plan, status, period, stripe_customer_id,
				stripe_subscription_id, current_period_end, cancel_at_period_end)
				SELECT gen_random_uuid(), w.id, ${q(plan)}, ${score === 20 ? "'past_due'" : "'active'"}, 'monthly',
				'cus_demo_${i}_' || md5(random()::text), 'sub_demo_${i}_' || md5(random()::text),
				now() + interval '19 days', ${cancelling}
				FROM workspaces w WHERE w.owner_id = ${id} AND w.kind = 'personal'`);
		sql(`INSERT INTO user_activity_days (user_id, day)
			SELECT ${id}, current_date - d FROM generate_series(${active}, ${active + 40}, 3) d
			ON CONFLICT DO NOTHING`);
		sql(`INSERT INTO customer_health (user_id, score, level, factors)
			VALUES (${id}, ${score}, '${level}', '${FACTORS[score] ?? '[]'}')`);
		sql(`INSERT INTO email_preferences (user_id, product_news, product_news_at, unsubscribe_token)
			VALUES (${id}, ${news}, ${news ? "now() - interval '40 days'" : 'NULL'},
			md5(random()::text) || md5(random()::text))`);
	});

	// A year of NPS answers, improving lately.
	const comments = [
		[10, 'The live assistant fixing my TikZ figures saved my thesis.'],
		[9, 'Compiles are fast and sharing with my supervisor just works.'],
		[4, 'Bibliography with biber broke twice this month.'],
		[8, 'Great, I would love a Zotero group library sync.'],
		[10, 'Better than anything I used before for papers.'],
		[6, 'A bit pricey for a PhD student.']
	] as const;
	sql(`INSERT INTO nps_responses (id, user_id, score, comment, created_at)
		SELECT gen_random_uuid(), (ARRAY[${ids.map(q).join(',')}]::uuid[])[1 + (g % ${ids.length})],
			LEAST(10, GREATEST(0, (5 + (g % 6) + (12 - m) / 3)::int)), NULL,
			date_trunc('month', now()) - make_interval(months => m) + interval '3 days' + make_interval(hours => g)
		FROM generate_series(0, 11) m, generate_series(1, 9) g`);
	comments.forEach(([score, text], i) =>
		sql(`INSERT INTO nps_responses (id, user_id, score, comment, created_at)
			VALUES (gen_random_uuid(), ${q(ids[i]!)}, ${score}, ${q(text)}, now() - interval '${i * 2 + 1} days')`)
	);

	const cancels = [
		['too_expensive', 'discount', 'discounted', null],
		['not_using', 'pause', 'paused', 'Back after the summer.'],
		['finished', 'pause', 'canceled', 'Thesis submitted, thanks for everything!'],
		['missing_feature', 'none', 'canceled', 'I need Word export for my journal.'],
		['switched', 'none', 'canceled', null],
		['too_expensive', 'discount', 'canceled', 'Our lab pays for another tool.'],
		['technical', 'pause', 'kept', 'Compiles timed out on my 300-page book.'],
		['too_expensive', 'discount', 'discounted', null],
		['not_using', 'pause', 'canceled', null]
	] as const;
	cancels.forEach(([reason, offer, outcome, detail], i) =>
		sql(`INSERT INTO cancel_feedback (id, user_id, reason, offer, outcome, detail, created_at)
			VALUES (gen_random_uuid(), ${q(ids[i % ids.length]!)}, '${reason}', '${offer}', '${outcome}',
			${detail ? q(detail) : 'NULL'}, now() - interval '${i * 5 + 2} days')`)
	);

	sql(`INSERT INTO lifecycle_sends (user_id, kind, sent_at)
		SELECT u, k, now() - make_interval(days => (random() * 25)::int)
		FROM unnest(ARRAY[${ids.map(q).join(',')}]::uuid[]) u,
		     unnest(ARRAY['welcome', 'getting_started', 'payment_failed']) k
		ON CONFLICT DO NOTHING`);
}

test('admin crm screenshots', async ({ page, browser }) => {
	test.setTimeout(400_000);
	// Only the demo accounts below are listed.
	sql(`UPDATE users SET deleted_at = now() WHERE deleted_at IS NULL`);
	sql(`TRUNCATE nps_responses, nps_prompts, cancel_feedback, campaign_sends, campaigns, segments,
		customer_health, lifecycle_sends, email_preferences, support_messages, support_tickets CASCADE`);

	const ids: string[] = [];
	for (const [name] of PEOPLE) {
		const user = someone(
			name
				.split(' ')[0]!
				.toLowerCase()
				.normalize('NFD')
				.replace(/[^a-z]/g, '')
		);
		const p = await newUser(browser, user);
		ids.push(sql(`SELECT id FROM users WHERE email = '${user}@example.com'`));
		await p.context().close();
	}
	seed(ids);

	// The customer side: Camille pays through Stripe, then thinks of leaving.
	const camille = someone('camille');
	const app = await newUser(browser, camille);
	const camilleId = sql(`SELECT id FROM users WHERE email = '${camille}@example.com'`);
	sql(`UPDATE users SET display_name = 'Camille Roux' WHERE id = '${camilleId}'`);
	await app.goto('/account/plan');
	await app
		.getByTestId('billing-plans')
		.getByTestId('billing-plan')
		.filter({ hasText: 'Pro' })
		.getByRole('button', { name: /^Upgrade to/ })
		.click();
	await expect(app).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await app.getByRole('button', { name: 'Subscribe' }).click();
	await expect(app.getByTestId('billing-status')).toContainText('Renews on', { timeout: 30_000 });
	await app.getByRole('button', { name: 'Cancel subscription' }).click();
	const dialog = app.getByTestId('cancel-dialog');
	await dialog.getByLabel('I don’t use it enough').check();
	await dialog.getByLabel(/Anything else/).fill('My thesis is on hold until the spring.');
	await app.screenshot({ path: `${dir}/app-cancel-reason.png` });
	await dialog.getByRole('button', { name: 'Continue' }).click();
	await expect(dialog.getByRole('heading', { name: 'Take a break instead?' })).toBeVisible();
	await app.screenshot({ path: `${dir}/app-cancel-offer.png` });
	await dialog.getByRole('button', { name: /^Pause for/ }).click();
	await expect(app.getByTestId('billing-notice')).toBeVisible();
	await app.screenshot({ path: `${dir}/app-cancel-paused.png` });

	// The NPS question, two weeks after sign-up.
	sql(`UPDATE users SET created_at = now() - interval '20 days' WHERE id = '${camilleId}'`);
	await app.goto('/projects');
	const nps = app.getByTestId('nps-prompt');
	await nps.getByRole('radio', { name: '9' }).click();
	await nps.getByLabel(/What do you like most/).fill('Writing with my supervisor in real time.');
	await app.screenshot({ path: `${dir}/app-nps.png` });
	await nps.getByRole('button', { name: 'Send' }).click();

	// Email choices, in the account and from an email's link.
	await app.goto('/account/notifications');
	await app.getByTestId('email-choices').scrollIntoViewIfNeeded();
	await app.screenshot({ path: `${dir}/app-email-choices.png` });
	const token = sql(`SELECT unsubscribe_token FROM email_preferences WHERE user_id = '${ids[0]}'`);
	await app.goto(`/email/preferences/${token}`);
	await expect(app.getByRole('heading', { name: 'Email preferences' })).toBeVisible();
	await app.screenshot({ path: `${dir}/app-unsubscribe-page.png` });

	// An idea through the Help button.
	await app.goto('/projects');
	await app.getByRole('button', { name: 'Help and support' }).click();
	await app.getByRole('radio', { name: 'Idea' }).click();
	await app.getByLabel('Subject').fill('Export to Word for journals');
	await app
		.getByLabel('What happened?')
		.fill('Some journals only accept .docx. A Word export of the PDF layout would save me hours.');
	await app.screenshot({ path: `${dir}/app-help-idea.png` });
	await app.getByRole('button', { name: 'Send', exact: true }).click();
	await expect(app.getByRole('link', { name: 'See the conversation' })).toBeVisible();

	// Demo names on what Camille left behind.
	sql(`UPDATE users SET email = 'camille.roux@ens-lyon.example' WHERE id = '${camilleId}'`);
	sql(`UPDATE support_tickets SET name = 'Camille Roux', email = 'camille.roux@ens-lyon.example'
		WHERE user_id = '${camilleId}'`);

	// The console.
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(someone('ops'));
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Today' })).toBeVisible();
	await expect(page.getByText('Paying customers at risk')).toBeVisible();
	await page.getByText('Paying customers at risk').scrollIntoViewIfNeeded();
	await page.screenshot({ path: `${dir}/today-at-risk.png` });

	// Segments.
	await page.getByRole('link', { name: 'Segments' }).click();
	await page.getByRole('button', { name: 'pro', exact: true }).click();
	await page.getByRole('button', { name: 'max', exact: true }).click();
	await page.getByLabel('Product news').selectOption('yes');
	await expect(page.getByText(/^4\s*customers$/)).toBeVisible();
	await page.getByLabel('Segment name').fill('Paying, agreed to news');
	await page.getByRole('button', { name: 'Save segment' }).click();
	await expect(page.getByText('Segment created.')).toBeVisible();
	await page.evaluate(() => {
		window.scrollTo(0, 0);
		for (const el of document.querySelectorAll('*')) if (el.scrollTop > 0) el.scrollTop = 0;
	});
	await page.screenshot({ path: `${dir}/segments.png` });

	// A campaign to that segment.
	await page.getByRole('link', { name: 'New campaign' }).click();
	await page.getByLabel('Internal name').fill('December release');
	await page.getByLabel('Subject').fill('New in TexInk: Word export and faster compiles');
	await page
		.getByLabel('Message')
		.fill(
			'Hi {name},\n\nThis month TexInk compiles twice as fast on long documents, and you can export any project to Word for journals that ask for .docx.\n\nThanks for writing with us,\nThe TexInk team'
		);
	await page.getByLabel('Button', { exact: true }).fill('Try it now');
	await page.getByLabel('Button opens').fill('/projects');
	await expect(page.getByText(/agreed to product news/)).toBeVisible();
	await page.screenshot({ path: `${dir}/campaign-editor.png` });
	await page.getByRole('button', { name: 'Create draft' }).click();
	await page.getByRole('button', { name: /^Send to \d+ people/ }).click();
	await page.screenshot({ path: `${dir}/campaign-confirm.png` });
	await page.getByRole('button', { name: 'Send now' }).click();
	await expect(page.getByText('Recipients')).toBeVisible();
	await page.waitForTimeout(1500);
	await page.reload();
	await expect(page.getByText('Recipients')).toBeVisible();
	await page.screenshot({ path: `${dir}/campaign-sent.png` });

	// Automatic emails.
	await page.getByRole('link', { name: 'Automatic emails' }).click();
	await expect(page.getByRole('heading', { name: 'Getting started' })).toBeVisible();
	await page.screenshot({ path: `${dir}/automatic-emails.png`, fullPage: true });
	await page.getByRole('button', { name: 'Edit' }).nth(1).click();
	await page.screenshot({ path: `${dir}/automatic-email-edit.png` });
	await page.keyboard.press('Escape');

	// Feedback.
	await page.getByRole('link', { name: 'Feedback' }).click();
	await expect(page.getByText('NPS, last 90 days')).toBeVisible();
	await page.screenshot({ path: `${dir}/feedback.png`, fullPage: true });

	// A customer at risk: health and relationship.
	await page.goto(`/admin/users/${ids[2]}?tab=relationship`);
	await expect(page.getByText('Account health')).toBeVisible();
	await page.screenshot({ path: `${dir}/customer-relationship.png`, fullPage: true });
});
