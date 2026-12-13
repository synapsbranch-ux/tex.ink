import { expect, type Page, test } from '@playwright/test';

import { emailedLink, fakeStripe, newProject, signIn, someone } from './helpers';

// Teams: create a team, start the Team plan through Stripe, invite a member
// who joins from the email, share a team project as a template that the
// member starts from, then the admin pages (projects, usage, audit export).

async function createTeam(page: Page, name: string): Promise<string> {
	await page.getByRole('link', { name: 'Teams' }).click();
	await page.getByRole('button', { name: 'New team' }).click();
	await page.getByLabel('Team name').fill(name);
	await page.getByRole('button', { name: 'Create team' }).click();
	await expect(page.getByRole('heading', { name })).toBeVisible();
	return page.url().split('/teams/')[1]!.split('?')[0]!;
}

test('a team with a paid plan, a member, a template and the admin pages', async ({
	page,
	browser
}) => {
	test.setTimeout(150_000);
	const ana = someone('ana');
	const bob = someone('bob');
	await signIn(page, ana);
	const id = await createTeam(page, 'Physics Lab');

	// Inviting needs the Team plan: one seat, paid on Stripe's page.
	await expect(page.getByLabel('Invite by email')).toBeDisabled();
	const upgrade = page.getByTestId('team-upgrade');
	await expect(upgrade).toContainText('per seat / month');
	await upgrade.getByRole('button', { name: 'Start for 1 seat' }).click();
	await expect(page).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await page.getByRole('button', { name: 'Subscribe' }).click();
	await expect(page).toHaveURL(new RegExp(`/teams/${id}\\?checkout=success`));
	await expect(page.getByTestId('team-plan')).toContainText('Team plan', { timeout: 30_000 });
	await expect(upgrade).toHaveCount(0);

	// Invite Bob, who joins from the email.
	await page.getByLabel('Invite by email').fill(`${bob}@example.com`);
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	await expect(page.getByText(`Invitation sent to ${bob}@example.com.`)).toBeVisible();
	const bobContext = await browser.newContext();
	const bobPage = await bobContext.newPage();
	await signIn(bobPage, bob);
	await bobPage.goto(emailedLink(`${bob}@example.com`, '/team-invite/'));
	await expect(bobPage.getByTestId('join-card')).toContainText('Physics Lab');
	await bobPage.getByTestId('join-button').click();
	await expect(bobPage).toHaveURL(new RegExp(`/teams/${id}$`));
	await expect(bobPage.getByTestId('team-member')).toHaveCount(2);
	await expect(bobPage.getByRole('tab', { name: 'Usage' })).toHaveCount(0);

	// A team project: the whole team can edit it; Ana makes it a template.
	await page.goto(`/projects?workspace=${id}`);
	await newProject(page, 'Lab report');
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const team = page.getByTestId('project-team');
	await expect(team).toContainText('Everyone in Physics Lab');
	await expect(team.getByLabel(/Everyone in/)).toHaveValue('editor');
	await team.getByRole('switch').click();
	await expect(team.getByRole('switch')).toBeChecked();
	await page.keyboard.press('Escape');

	// Bob starts a project from the template.
	await bobPage.reload();
	await bobPage.getByRole('tab', { name: 'Templates' }).click();
	await bobPage
		.getByTestId('team-templates')
		.getByRole('button', { name: 'Use this template' })
		.click();
	await expect(bobPage).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(bobPage.getByText('Lab report (copy)').first()).toBeVisible();
	await bobContext.close();

	// The admin pages.
	await page.goto(`/teams/${id}`);
	await page.getByRole('tab', { name: 'Projects' }).click();
	await expect(page.getByTestId('team-project-counts')).toContainText('2');
	await page.getByRole('tab', { name: 'Usage' }).click();
	await expect(page.getByTestId('team-usage').locator('tbody tr')).toHaveCount(2);
	await page.getByRole('tab', { name: 'Settings' }).click();
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Download CSV' }).click();
	const csv = await (await download).createReadStream();
	let text = '';
	for await (const chunk of csv) text += chunk;
	expect(text).toContain('member_joined');
	expect(text).toContain('team_access_changed');
});
