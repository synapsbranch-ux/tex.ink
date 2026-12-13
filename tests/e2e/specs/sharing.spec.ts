import { expect, test, type Page } from '@playwright/test';

import {
	editor,
	emailedLink,
	grantPlan,
	newProject,
	signIn,
	someone,
	watchConsole
} from './helpers';

// Sharing: invite by email within the plan's collaborator limit, accept from
// the emailed link after signing in, see a role change and a removal reach
// the open editor, accept from the dashboard, the public page without an
// account, and the sharing activity.

async function signInHere(page: Page, user: string) {
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
}

async function openShare(page: Page) {
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const dialog = page.getByTestId('share-dialog');
	await expect(dialog.getByTestId('member-row').first()).toBeVisible();
	return dialog;
}

test('share by email, change roles live, links and the public page', async ({ page, browser }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	const owner = someone('olivia');
	const bob = someone('bob');
	const dave = someone('dave');
	await signIn(page, owner);
	await newProject(page, 'Shared paper');

	// The free plan allows one collaborator; a pending invitation counts.
	let dialog = await openShare(page);
	await dialog.getByTestId('invite-email').fill(`${bob}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('editor');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByRole('status')).toHaveText(`Invitation sent to ${bob}@example.com.`);
	await expect(dialog.getByTestId('invitation-row')).toContainText(`${bob}@example.com`);
	await expect(dialog.getByTestId('collaborator-limit')).toContainText('1 of 1 collaborator');
	await expect(dialog.getByRole('link', { name: 'Upgrade for more' })).toBeVisible();
	await expect(dialog.getByTestId('invite-submit')).toBeDisabled();
	await page.keyboard.press('Escape');
	grantPlan(owner, 'pro');

	// Bob opens the emailed link: the page says what it is, then he signs in and accepts.
	const bobContext = await browser.newContext();
	const bobPage = await bobContext.newPage();
	const bobProblems = watchConsole(bobPage);
	await bobPage.goto(emailedLink(`${bob}@example.com`, '/invite/'));
	const card = bobPage.getByTestId('join-card');
	await expect(card.getByRole('heading')).toHaveText(/invited you to “Shared paper”/);
	await expect(card).toContainText('You will be able to edit it.');
	await expect(card).toContainText(`b••@example.com`);
	await signInHere(bobPage, bob);
	await card.getByTestId('join-button').click();
	await expect(bobPage).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await expect(editor(bobPage)).toContainText('\\documentclass');
	await expect(bobPage.locator('header').getByText('editor', { exact: true })).toBeVisible();

	// Bob sees the members by name only; the owner sees addresses.
	const bobDialog = await openShare(bobPage);
	await expect(bobDialog.getByTestId('member-row')).toHaveCount(2);
	await expect(bobDialog).not.toContainText('@example.com');
	await expect(bobDialog.getByRole('button', { name: 'Leave project' })).toBeVisible();
	await bobPage.keyboard.press('Escape');

	// The owner makes Bob a viewer: his open editor follows at once.
	dialog = await openShare(page);
	const bobRow = dialog.getByTestId('member-row').filter({ hasText: `${bob}@example.com` });
	await bobRow.getByRole('combobox').selectOption('viewer');
	await expect(bobPage.locator('header').getByText('viewer', { exact: true })).toBeVisible();

	// Dave gets an invitation and accepts it from his dashboard.
	await dialog.getByTestId('invite-email').fill(`${dave}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('reviewer');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByTestId('invitation-row')).toContainText(`${dave}@example.com`);
	const daveContext = await browser.newContext();
	const davePage = await daveContext.newPage();
	await signIn(davePage, dave);
	const invitations = davePage.getByTestId('invitations');
	await expect(invitations).toContainText('“Shared paper”');
	await expect(invitations).toContainText('to comment and suggest changes');
	await invitations.getByRole('button', { name: 'Accept' }).click();
	await expect(editor(davePage)).toContainText('\\documentclass');
	await expect(davePage.locator('header').getByText('reviewer', { exact: true })).toBeVisible();

	// The public page shows the files and source to anyone with the link.
	await dialog.getByRole('tab', { name: 'Links' }).click();
	const publicLink = dialog.getByTestId('link-public');
	await publicLink.getByRole('switch').click();
	const url = await publicLink.getByTestId('link-url-public').inputValue();
	expect(url).toMatch(/\/view\/[0-9a-f]{64}$/);
	await expect(dialog.getByTestId('link-edit').getByRole('switch')).not.toBeChecked();
	const guest = await browser.newContext();
	const guestPage = await guest.newPage();
	await guestPage.goto(url);
	const view = guestPage.getByTestId('public-view');
	await expect(view.getByRole('heading', { name: 'Shared paper' })).toBeVisible();
	await expect(view.getByTestId('public-source')).toContainText('\\documentclass');
	await expect(view).not.toContainText('@example.com');
	await expect(view.getByRole('button', { name: 'Sign in', exact: true })).toBeVisible();

	// Turning the page off ends it.
	await publicLink.getByRole('switch').click();
	await expect(publicLink.getByTestId('link-url-public')).toHaveCount(0);
	await guestPage.reload();
	await expect(
		guestPage.getByRole('heading', { name: 'This page is not available' })
	).toBeVisible();

	// The activity lists every sharing step, newest first.
	await dialog.getByRole('tab', { name: 'Activity' }).click();
	const activity = dialog.getByTestId('sharing-activity');
	await expect(activity.locator('li').first()).toContainText('turned off the public page');
	await expect(activity).toContainText(`invited ${bob}@example.com (can edit)`);
	await expect(activity).toContainText('accepted an invitation (can edit)');
	await expect(activity).toContainText('changed the role of');

	// Removing Bob closes his editor.
	await dialog.getByRole('tab', { name: 'People' }).click();
	await bobRow.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: 'Remove from project' }).click();
	await page
		.getByRole('dialog', { name: /^Remove / })
		.getByRole('button', { name: 'Remove' })
		.click();
	await expect(dialog.getByTestId('member-row')).toHaveCount(2);
	await expect(bobPage.getByText('You no longer have access to this project.')).toBeVisible();

	await Promise.all([bobContext.close(), daveContext.close(), guest.close()]);
	// The public page answers 404 once turned off: expected.
	expect(problems).toEqual([]);
	expect(bobProblems.filter((p) => !p.includes('HTTP 4'))).toEqual([]);
});
