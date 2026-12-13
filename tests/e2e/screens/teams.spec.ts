import { expect, test } from '@playwright/test';

import { emailedLink, newProject, signIn, someone } from '../specs/helpers';

// Team screenshots: the teams page, starting the Team plan, members and
// invitations, a project's team access in Share, templates, the admin
// console tabs, and the team page on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/teams`;

test('team screenshots', async ({ page, browser }) => {
	test.setTimeout(180_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	const ana = someone('ana');
	await signIn(page, ana);
	await page.getByRole('link', { name: 'Teams' }).click();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/0-no-teams.png` });
	await page.getByRole('button', { name: 'New team' }).click();
	await page.getByLabel('Team name').fill('Physics Lab');
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/1-new-team.png` });
	await page.getByRole('button', { name: 'Create team' }).click();
	await expect(page.getByTestId('team-upgrade')).toBeVisible();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/2-start-plan.png` });
	const id = page.url().split('/teams/')[1]!;

	await page.getByRole('button', { name: 'Start for 1 seat' }).click();
	await page.getByRole('button', { name: 'Subscribe' }).click();
	await expect(page.getByTestId('team-plan')).toContainText('Team plan', { timeout: 30_000 });

	// Two colleagues join, one invitation stays pending.
	const members = [someone('bob'), someone('chloe')];
	for (const m of members) {
		await page.getByLabel('Invite by email').fill(`${m}@example.com`);
		await page.getByRole('button', { name: 'Invite', exact: true }).click();
		await expect(page.getByText(`Invitation sent to ${m}@example.com.`)).toBeVisible();
		const ctx = await browser.newContext();
		const p = await ctx.newPage();
		await signIn(p, m);
		await p.goto(emailedLink(`${m}@example.com`, '/team-invite/'));
		if (m === members[0]) {
			await p.setViewportSize({ width: 1440, height: 900 });
			await expect(p.getByTestId('join-card')).toBeVisible();
			await p.waitForTimeout(300);
			await p.screenshot({ path: `${dir}/3-invitation.png` });
		}
		await p.getByTestId('join-button').click();
		await expect(p).toHaveURL(/\/teams\//);
		await ctx.close();
	}
	await page.getByLabel('Invite by email').fill('dana@example.org');
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	await page.reload();
	await expect(page.getByTestId('team-member')).toHaveCount(3);
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/4-members.png` });

	// Team projects and a template.
	await page.goto(`/projects?workspace=${id}`);
	await newProject(page, 'Lab report template');
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const team = page.getByTestId('project-team');
	await team.getByRole('switch').click();
	await expect(team.getByRole('switch')).toBeChecked();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/5-share-team-access.png` });
	await page.keyboard.press('Escape');
	await page.goto(`/projects?workspace=${id}`);
	await newProject(page, 'Spectroscopy results');

	await page.goto(`/teams/${id}`);
	await page.getByRole('tab', { name: 'Templates' }).click();
	await expect(page.getByTestId('team-templates')).toBeVisible();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/6-templates.png` });
	await page.getByRole('tab', { name: 'Projects' }).click();
	await expect(page.getByTestId('team-project-counts')).toBeVisible();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/7-projects.png` });
	await page.getByRole('tab', { name: 'Usage' }).click();
	await expect(page.getByTestId('team-usage')).toBeVisible();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/8-usage.png` });
	await page.getByRole('tab', { name: 'Settings' }).click();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/9-settings.png` });
	const activity = page.getByTestId('team-activity');
	await activity.scrollIntoViewIfNeeded();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/9b-activity.png` });

	await page.goto('/teams');
	await expect(page.getByTestId('team-list')).toBeVisible();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/10-teams.png` });

	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto(`/teams/${id}`);
	await expect(page.getByTestId('team-member').first()).toBeVisible();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/11-phone.png` });
});
