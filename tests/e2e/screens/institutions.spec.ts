import { expect, test } from '@playwright/test';

import { fakeOidc, signIn } from '../specs/helpers';

// Company sign-in screenshots: the domain card before and after
// verification, connecting the university's sign-in, a student's suggestion,
// the admin's join requests, and the company sign-in page (also on a phone).

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/institutions`;

test('company sign-in screenshots', async ({ page, browser }) => {
	test.setTimeout(180_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	const tag = Date.now().toString(36);
	const domain = `univ-lyon${tag}.fr`;
	await signIn(page, `marie${tag}@${domain}`);
	await page.goto('/teams');
	await page.getByRole('button', { name: 'New team' }).click();
	await page.getByLabel('Team name').fill('University of Lyon');
	await page.getByRole('button', { name: 'Create team' }).click();
	await expect(page.getByTestId('team-upgrade')).toBeVisible();
	const id = page.url().split('/teams/')[1]!.split('?')[0]!;
	await page.getByRole('button', { name: 'Start for 1 seat' }).click();
	await page.getByRole('button', { name: 'Subscribe' }).click();
	await expect(page.getByTestId('team-plan')).toContainText('Team plan', { timeout: 30_000 });

	await page.goto(`/teams/${id}`);
	await page.getByRole('tab', { name: 'Settings' }).click();
	const domains = page.getByTestId('team-domains');
	await domains.getByLabel('Domain').fill(domain);
	await domains.getByRole('button', { name: 'Add domain' }).click();
	const row = domains.getByTestId('team-domain');
	await expect(row).toContainText('Not verified yet');
	await domains.scrollIntoViewIfNeeded();
	await page.waitForTimeout(400);
	await domains.screenshot({ path: `${dir}/0-domain-record.png` });

	const name = await row.locator('dd').nth(0).getAttribute('title');
	const value = await row.locator('dd').nth(1).getAttribute('title');
	await page.request.post(`${fakeOidc}/_test/txt`, { data: { name, value } });
	await row.getByRole('button', { name: 'Verify' }).click();
	await expect(row).toContainText('Verified');
	await page.waitForTimeout(300);
	await domains.screenshot({ path: `${dir}/1-domain-verified.png` });

	const sso = page.getByTestId('team-sso');
	await sso.getByLabel('Button name').fill('Université de Lyon');
	await sso.getByLabel('Issuer').fill('https://login.univ-lyon.fr');
	await sso.getByLabel('Client ID').fill('texink');
	await sso.getByLabel('Client secret').fill('secret-value');
	await sso.scrollIntoViewIfNeeded();
	await page.waitForTimeout(300);
	await sso.screenshot({ path: `${dir}/2-connect-sign-in.png` });
	await sso.getByRole('button', { name: 'Connect' }).click();
	await expect(sso.getByRole('button', { name: 'Disconnect' })).toBeVisible();
	await page.waitForTimeout(300);
	await sso.screenshot({ path: `${dir}/3-sign-in-connected.png` });

	// A student signs in with their university address.
	const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
	const student = await ctx.newPage();
	await signIn(student, `lucas${tag}@${domain}`);
	await expect(student.getByTestId('team-suggestion')).toBeVisible();
	await student.waitForTimeout(400);
	await student.screenshot({ path: `${dir}/4-student-suggestion.png` });
	await student.getByRole('button', { name: 'Ask to join' }).click();
	await expect(student.getByTestId('team-suggestion')).toContainText('waiting');
	await ctx.close();

	await page.getByRole('tab', { name: 'Members' }).click();
	await page.reload();
	await expect(page.getByTestId('join-requests')).toBeVisible();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/5-join-request.png` });

	// The sign-in page, signed out, on a laptop and a phone.
	const out = await browser.newContext({ viewport: { width: 1440, height: 900 } });
	const p = await out.newPage();
	await p.goto('/projects');
	await p.getByRole('button', { name: 'Sign in with your company or university' }).waitFor();
	await p.waitForTimeout(300);
	await p.screenshot({ path: `${dir}/6-sign-in.png` });
	await p.getByRole('button', { name: 'Sign in with your company or university' }).click();
	await p.getByLabel('Work or university email').fill(`lucas@${domain}`);
	await p.waitForTimeout(300);
	await p.screenshot({ path: `${dir}/7-company-sign-in.png` });
	await out.close();

	const phone = await browser.newContext({
		viewport: { width: 390, height: 844 },
		deviceScaleFactor: 3,
		isMobile: true
	});
	const m = await phone.newPage();
	await m.goto('/projects');
	await m.getByRole('button', { name: 'Sign in with your company or university' }).click();
	await m.getByLabel('Work or university email').fill(`lucas@${domain}`);
	await m.waitForTimeout(300);
	await m.screenshot({ path: `${dir}/8-company-sign-in-phone.png` });
	await phone.close();
});
