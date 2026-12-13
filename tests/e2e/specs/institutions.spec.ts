import { expect, type Page, test } from '@playwright/test';

import { fakeOidc, fakeStripe, signIn } from './helpers';

// Company sign-in: a team proves it owns its email domain with a DNS record,
// people from that domain see the team and ask to join, an admin approves,
// the team connects its own identity provider, and "Sign in with your
// company" sends people to it.

async function teamOnPlan(page: Page, name: string): Promise<string> {
	await page.goto('/teams');
	await page.getByRole('button', { name: 'New team' }).click();
	await page.getByLabel('Team name').fill(name);
	await page.getByRole('button', { name: 'Create team' }).click();
	await expect(page.getByRole('heading', { name })).toBeVisible();
	const id = page.url().split('/teams/')[1]!.split('?')[0]!;
	await page.getByTestId('team-upgrade').getByRole('button', { name: 'Start for 1 seat' }).click();
	await expect(page).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await page.getByRole('button', { name: 'Subscribe' }).click();
	await expect(page.getByTestId('team-plan')).toContainText('Team plan', { timeout: 30_000 });
	return id;
}

test('a verified domain, a join request, and company sign-in', async ({ page, browser }) => {
	test.setTimeout(150_000);
	const tag = Date.now().toString(36);
	const domain = `univ${tag}.edu`;
	await signIn(page, `prof${tag}@${domain}`);
	const id = await teamOnPlan(page, `Univ ${tag}`);

	// Add the domain and publish the TXT record it asks for.
	await page.goto(`/teams/${id}`);
	await page.getByRole('tab', { name: 'Settings' }).click();
	const domains = page.getByTestId('team-domains');
	await domains.getByLabel('Domain').fill(domain);
	await domains.getByRole('button', { name: 'Add domain' }).click();
	const row = domains.getByTestId('team-domain');
	await expect(row).toContainText('Not verified yet');
	const name = await row.locator('dd').nth(0).getAttribute('title');
	const value = await row.locator('dd').nth(1).getAttribute('title');
	expect(name).toBe(`_texink-challenge.${domain}`);

	// Verify fails until the record exists, then succeeds.
	await row.getByRole('button', { name: 'Verify' }).click();
	await expect(domains.getByRole('alert')).toContainText(/record/i);
	await page.request.post(`${fakeOidc}/_test/txt`, { data: { name, value } });
	await row.getByRole('button', { name: 'Verify' }).click();
	await expect(row).toContainText('Verified');
	await expect(row.getByLabel(`When someone from ${domain} signs in`)).toHaveValue('request');

	// Connect the university's own sign-in.
	const sso = page.getByTestId('team-sso');
	await sso.getByLabel('Button name').fill('University sign-in');
	await sso.getByLabel('Issuer').fill(`https://login.${domain}`);
	await sso.getByLabel('Client ID').fill('texink');
	await sso.getByLabel('Client secret').fill('s3cret');
	await sso.getByRole('button', { name: 'Connect' }).click();
	await expect(sso).toContainText('University sign-in');
	await expect(sso.getByRole('button', { name: 'Disconnect' })).toBeVisible();
	const calls = (await (await page.request.get(`${fakeOidc}/_test/management`)).json()) as {
		call: string;
		body: unknown;
	}[];
	expect(calls.some((c) => c.call.includes('/idps/generic_oidc'))).toBe(true);

	// A student from the same domain sees the team and asks to join.
	const studentContext = await browser.newContext();
	const student = await studentContext.newPage();
	await signIn(student, `student${tag}@${domain}`);
	const suggestion = student.getByTestId('team-suggestion');
	await expect(suggestion).toContainText(`Univ ${tag}`);
	await suggestion.getByRole('button', { name: 'Ask to join' }).click();
	await expect(suggestion).toContainText('Your request is waiting for an admin.');

	// The admin approves; the student is now a member.
	await page.getByRole('tab', { name: 'Members' }).click();
	await page.reload();
	const requests = page.getByTestId('join-requests');
	await expect(requests).toContainText(`student${tag}@${domain}`);
	await requests.getByRole('button', { name: 'Approve' }).click();
	await expect(requests).toHaveCount(0);
	await expect(page.getByTestId('team-member')).toHaveCount(2);
	await student.goto(`/teams/${id}`);
	await expect(student.getByRole('heading', { name: `Univ ${tag}` })).toBeVisible();
	await studentContext.close();

	// Signed out: company sign-in finds the team's login from the address.
	const outContext = await browser.newContext();
	const out = await outContext.newPage();
	await out.goto('/projects');
	await out.getByRole('button', { name: 'Sign in with your company or university' }).click();
	await out.getByLabel('Work or university email').fill(`nobody${tag}@elsewhere${tag}.org`);
	await out.getByRole('button', { name: 'Continue' }).click();
	await expect(out.getByRole('alert')).toContainText('has not set up company sign-in');
	await out.getByLabel('Work or university email').fill(`new${tag}@${domain}`);
	await out.getByRole('button', { name: 'Continue' }).click();
	await expect(out.getByText('Company login')).toBeVisible();
	await expect(out.locator('[data-org]')).toHaveAttribute('data-org', /^org-/);
	await outContext.close();
});
