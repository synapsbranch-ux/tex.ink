import { execFileSync } from 'node:child_process';

import { expect, type Page, test } from '@playwright/test';

import { newProject, signIn, someone } from '../specs/helpers';

// Admin console screenshots. The charts need history, so this seeds a month
// of demo activity (sign-ups, active days, compiles, AI calls, snapshots, a
// team and two extra workers) into the e2e database first. Demo data only:
// never point this at a real database.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/admin`;
const db = process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink';

function sql(query: string): string {
	return execFileSync('psql', [db, '-v', 'ON_ERROR_STOP=1', '-qAt', '-c', query], {
		encoding: 'utf8'
	});
}

async function adminSignIn(page: Page, user: string) {
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible();
}

function seed(owner: string, project: string) {
	sql(`
	-- A month of sign-ups that grows, with activity on most days after joining.
	INSERT INTO users (id, subject, email, email_verified, display_name, created_at, last_seen_at)
	SELECT gen_random_uuid(), 'demo-' || g || '-' || extract(epoch FROM now())::bigint,
	       'researcher' || g || '-' || (extract(epoch FROM now())::bigint % 10000) || '@univ-demo.edu', true,
	       'Researcher ' || g,
	       now() - make_interval(days => 29 - (g * 29 / 140), hours => (g * 7) % 24),
	       now() - make_interval(hours => (g * 5) % 70)
	FROM generate_series(1, 140) g;
	INSERT INTO user_activity_days (user_id, day)
	SELECT u.id, d::date FROM users u
	CROSS JOIN generate_series((now() - interval '29 days')::date, now()::date, interval '1 day') d
	WHERE u.subject LIKE 'demo-%' AND d::date >= u.created_at::date
	  AND (abs(hashtext(u.id::text || d::text)) % 100) < 55
	ON CONFLICT DO NOTHING;
	-- Daily snapshots of totals.
	INSERT INTO platform_snapshots (day, users, projects, storage_bytes)
	SELECT d::date, 40 + (29 - (now()::date - d::date)) * 5, 90 + (29 - (now()::date - d::date)) * 11,
	       (2.1e9 + (29 - (now()::date - d::date)) * 6.5e7)::bigint
	FROM generate_series((now() - interval '29 days')::date, (now() - interval '1 day')::date, interval '1 day') d
	ON CONFLICT (day) DO NOTHING;
	-- Compiles of the demo project, with waits and a few failures.
	INSERT INTO compiles (id, project_id, workspace_id, requested_by, state, engine, main_file, timeout_secs,
	                      manifest, worker_name, queued_at, started_at, finished_at, duration_ms, pages)
	SELECT gen_random_uuid(), p.id, p.workspace_id, p.owner_id,
	       (CASE WHEN g % 13 = 0 THEN 'failed' WHEN g % 41 = 0 THEN 'timed_out' ELSE 'succeeded' END)::compile_state,
	       'pdflatex', 'main.tex', 240, '[]'::jsonb,
	       (ARRAY['compiler-eu-1', 'compiler-eu-2', 'compiler-us-1'])[1 + g % 3],
	       now() - make_interval(mins => g * 31),
	       now() - make_interval(mins => g * 31) + make_interval(secs => 0.2 + (g % 9) * 0.35),
	       now() - make_interval(mins => g * 31) + make_interval(secs => 2 + (g % 7)),
	       1800 + (g % 7) * 950, 12 + g % 5
	FROM projects p, generate_series(1, 1300) g WHERE p.id = '${project}';
	-- AI calls across models and features.
	INSERT INTO ai_usage (id, workspace_id, user_id, project_id, operation, model, prompt_tokens,
	                      completion_tokens, cost_micro_usd, millicredits, created_at)
	SELECT gen_random_uuid(), w.id, w.owner_id, '${project}',
	       (ARRAY['agent', 'quick:rephrase', 'quick:fix_error', 'figure', 'image', 'quick:translate'])[1 + g % 6],
	       (ARRAY['anthropic/claude-opus-5.5', 'anthropic/claude-haiku-5.5', 'anthropic/claude-sonnet-5.5',
	              'google/gemini-3-pro-image'])[1 + (g * 7) % 4],
	       900 + (g * 37) % 6000, 200 + (g * 13) % 1800,
	       4000 + (g * 173) % 38000, 400 + (g * 17) % 3800,
	       now() - make_interval(mins => g * 23)
	FROM workspaces w, generate_series(1, 1800) g
	WHERE w.kind = 'personal' AND w.owner_id = (SELECT id FROM users WHERE email = '${owner}@example.com');
	-- Two more workers on another server.
	INSERT INTO compile_workers (id, name, server_origin, tier, slots, running)
	VALUES (gen_random_uuid(), 'compiler-eu-1', 'http://10.0.1.12:8080', 'gvisor', 8, 5),
	       (gen_random_uuid(), 'compiler-eu-2', 'http://10.0.1.12:8080', 'gvisor', 8, 3);
	`);
}

test('admin console screenshots', async ({ page, browser }) => {
	test.setTimeout(240_000);
	const owner = someone('marie');
	const userContext = await browser.newContext();
	const userPage = await userContext.newPage();
	await signIn(userPage, owner);
	await newProject(userPage, 'Quantum transport thesis');
	const project = userPage.url().split('/project/')[1]!;
	await userPage.goto('/projects');
	seed(owner, project);
	sql(`
	WITH t AS (
	  INSERT INTO workspaces (id, kind, name) VALUES (gen_random_uuid(), 'team', 'Université de Lyon — Physique')
	  RETURNING id)
	INSERT INTO workspace_members (workspace_id, user_id, role)
	SELECT t.id, u.id, CASE WHEN u.email LIKE '${owner}%' THEN 'admin' ELSE 'member' END::workspace_role
	FROM t, users u WHERE u.email LIKE '${owner}%' OR u.subject LIKE 'demo-1_-%';
	`);
	// Keep the stats current and the demo workers fresh while shooting.
	sql(`UPDATE compile_workers SET last_seen_at = now()`);

	await page.setViewportSize({ width: 1440, height: 900 });
	await adminSignIn(page, someone('ops'));
	await page.waitForTimeout(800);
	await page.screenshot({ path: `${dir}/1-overview.png`, fullPage: true });

	await page.getByRole('link', { name: 'Statistics' }).first().click();
	await page.waitForTimeout(800);
	await page.screenshot({ path: `${dir}/2-statistics.png`, fullPage: true });

	await page.getByRole('link', { name: 'Users' }).first().click();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/3-users.png` });
	await page.getByRole('searchbox', { name: 'Search users' }).fill(owner);
	await page.getByRole('link', { name: new RegExp(owner, 'i') }).click();
	await page.getByRole('button', { name: 'Grant credits' }).click();
	await page.getByLabel('Credits', { exact: true }).fill('500');
	await page.getByLabel('Reason', { exact: true }).fill('Thesis deadline, support ticket 4821');
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/4-grant-credits.png` });
	await page.getByRole('button', { name: 'Grant credits' }).last().click();
	await page.getByRole('button', { name: 'Grant a plan' }).click();
	await page.getByLabel('Plan', { exact: true }).selectOption('pro');
	await page.getByLabel('Reason', { exact: true }).fill('Campus ambassador');
	await page.getByRole('button', { name: 'Grant plan' }).click();
	await expect(page.getByText('Granted by an admin: Campus ambassador')).toBeVisible();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/5-user.png`, fullPage: true });
	await page.getByRole('button', { name: 'Ban', exact: true }).click();
	await page.getByLabel('Reason', { exact: true }).fill('Automated spam projects');
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/6-ban.png` });
	await page.keyboard.press('Escape');

	await page.getByRole('link', { name: 'Quantum transport thesis' }).first().click();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/7-project.png`, fullPage: true });

	await page.getByRole('link', { name: 'Organizations' }).first().click();
	await page
		.getByRole('link', { name: /Université de Lyon/ })
		.first()
		.click();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/8-organization.png`, fullPage: true });

	await page.getByRole('link', { name: 'AI usage' }).first().click();
	await page.waitForTimeout(800);
	await page.screenshot({ path: `${dir}/9-ai.png`, fullPage: true });

	sql(`UPDATE compile_workers SET last_seen_at = now()`);
	await page.getByRole('link', { name: 'Compile workers' }).first().click();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/10-workers.png` });

	await page.getByRole('link', { name: 'Plans' }).first().click();
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/11-plans.png` });
	await page.getByRole('button', { name: 'New contract plan' }).click();
	await page.getByLabel('Plan id').fill('uni-lyon');
	await page.getByLabel('Name', { exact: true }).fill('Université de Lyon');
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/12-contract-plan.png` });
	await page.keyboard.press('Escape');

	await page.getByRole('link', { name: 'Banners' }).first().click();
	await page
		.getByLabel('Message', { exact: true })
		.fill('Scheduled maintenance tonight from 22:00 to 22:30 UTC. Compiles may be slower.');
	await page.getByLabel('Level', { exact: true }).selectOption('warning');
	await page.getByRole('button', { name: 'Publish now' }).click();
	await expect(userPage.getByTestId('system-banner')).toBeVisible();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/13-banners.png` });
	await userPage.waitForTimeout(400);
	await userPage.setViewportSize({ width: 1440, height: 900 });
	await userPage.screenshot({ path: `${dir}/14-banner-live.png` });
	await page.getByRole('button', { name: 'End now' }).first().click();
	await page.getByRole('button', { name: 'End banner' }).click();

	await page.getByRole('link', { name: 'Audit log' }).first().click();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/15-audit.png` });

	// Collapsed sidebar, dark mode.
	await page.getByRole('link', { name: 'Overview' }).first().click();
	await page.getByRole('button', { name: 'Collapse the sidebar' }).click();
	await page.emulateMedia({ colorScheme: 'dark' });
	await page.evaluate(() => {
		localStorage.setItem('mode-watcher-mode', 'dark');
		document.documentElement.classList.add('dark');
	});
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/16-dark-collapsed.png` });
	await page.getByRole('button', { name: 'Expand the sidebar' }).click();
	await page.evaluate(() => {
		localStorage.setItem('mode-watcher-mode', 'light');
		document.documentElement.classList.remove('dark');
	});

	// Phone.
	await page.setViewportSize({ width: 390, height: 844 });
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/17-phone-overview.png` });
	await page.getByRole('button', { name: 'Open the menu' }).click();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/18-phone-menu.png` });
	await page.getByRole('link', { name: 'Users' }).first().click();
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/19-phone-users.png` });

	await userContext.close();
});
