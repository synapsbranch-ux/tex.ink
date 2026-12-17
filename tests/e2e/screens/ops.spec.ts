import { execFileSync } from 'node:child_process';

import { expect, test } from '@playwright/test';

import { signIn, someone } from '../specs/helpers';

// Screenshots of phase 4 of the back office: product usage, feature flags,
// background jobs, abuse and fraud, privacy requests, the status page and
// maintenance mode, plus the public status page and "Your data" in the app.
// Demo data only: this hides every other account and empties the compile,
// AI and status tables, so never point it at a real database.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/admin-ops`;
const db = process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink';

function sql(query: string): string {
	return execFileSync('psql', [db, '-v', 'ON_ERROR_STOP=1', '-qAt', '-c', query], {
		encoding: 'utf8'
	}).trim();
}

const FIRST = [
	'Ada',
	'Lucas',
	'Chloé',
	'Hugo',
	'Emma',
	'Noah',
	'Léa',
	'Jules',
	'Inès',
	'Louis',
	'Manon',
	'Arthur',
	'Sofia',
	'Yanis',
	'Camille',
	'Malo',
	'Nina',
	'Théo',
	'Alice',
	'Rayan'
];
const LAST = [
	'Martin',
	'Bernard',
	'Dubois',
	'Laurent',
	'Petit',
	'Moreau',
	'Fontaine',
	'Girard',
	'Roux',
	'Lefèvre',
	'Mercier',
	'Blanc',
	'Garnier',
	'Chevalier',
	'Muller',
	'Henry',
	'Rousseau'
];
const SCHOOLS = [
	'univ-lyon.example',
	'inria.example',
	'ens.example',
	'sorbonne.example',
	'cnrs.example',
	'epfl.example',
	'polytechnique.example',
	'gmail.example',
	'outlook.example'
];

function seed() {
	const arr = (xs: string[]) => `ARRAY[${xs.map((x) => `'${x.replace(/'/g, "''")}'`).join(',')}]`;
	sql(`
		SELECT setseed(0.42);
		-- 180 people who signed up over the last 10 weeks, more lately.
		CREATE TEMP TABLE demo AS
		SELECT gen_random_uuid() AS id, g,
		       (${arr(FIRST)})[1 + (g * 7) % ${FIRST.length}] || ' ' ||
		       (${arr(LAST)})[1 + (g * 3) % ${LAST.length}] AS name,
		       now() - make_interval(days => (70 * power(random(), 1.6))::int,
		                             hours => (random() * 23)::int) AS joined,
		       random() AS r1, random() AS r2, random() AS r3
		  FROM generate_series(1, 180) g;
		INSERT INTO users (id, subject, email, email_verified, display_name, created_at)
		SELECT id, 'demo-ops-' || g || '-' || replace(gen_random_uuid()::text, '-', ''),
		       lower(translate(split_part(name, ' ', 1), 'éèàç', 'eeac')) || '.' ||
		       lower(translate(split_part(name, ' ', 2), 'éèàç', 'eeac')) || g || '@' ||
		       (${arr(SCHOOLS)})[1 + g % ${SCHOOLS.length}],
		       true, name, joined FROM demo;
		INSERT INTO workspaces (id, kind, name, owner_id, created_at)
		SELECT gen_random_uuid(), 'personal', name, id, joined FROM demo;

		-- How far they got: 78% a project, 61% a PDF, 24% shared, 9% paid.
		CREATE TEMP TABLE demo_projects AS
		SELECT gen_random_uuid() AS id, d.id AS owner, w.id AS ws, d.joined, d.r1, d.r2, d.r3
		  FROM demo d JOIN workspaces w ON w.owner_id = d.id WHERE d.r1 < 0.78;
		INSERT INTO projects (id, workspace_id, owner_id, name, created_at)
		SELECT id, ws, owner, 'Thesis', joined + interval '20 minutes' FROM demo_projects;
		INSERT INTO project_share_links (project_id, kind, token, created_by, created_at)
		SELECT id, 'read', replace(gen_random_uuid()::text, '-', '') || replace(gen_random_uuid()::text, '-', ''), owner, joined + interval '3 days'
		  FROM demo_projects WHERE r2 < 0.31 AND r1 < 0.6;
		INSERT INTO subscriptions (id, workspace_id, plan, status, period, stripe_customer_id,
		                           stripe_subscription_id, current_period_end)
		SELECT gen_random_uuid(), ws, CASE WHEN r3 < 0.5 THEN 'pro' ELSE 'max' END, 'active', 'monthly',
		       'cus_ops_' || replace(gen_random_uuid()::text, '-', ''), 'sub_ops_' || replace(gen_random_uuid()::text, '-', ''), now() + interval '20 days'
		  FROM demo_projects WHERE r3 < 0.115;

		-- Activity: most come back the first weeks, fewer later.
		INSERT INTO user_activity_days (user_id, day)
		SELECT d.id, (d.joined + make_interval(days => k))::date
		  FROM demo d, generate_series(0, 70) k
		 WHERE d.joined + make_interval(days => k) < now()
		   AND random() < CASE WHEN k = 0 THEN 1 ELSE 0.62 * exp(-k / (14.0 + 40 * d.r2)) END
		ON CONFLICT DO NOTHING;

		-- Compiles of the last 30 days: most work, some fail on common errors.
		INSERT INTO compiles (id, project_id, workspace_id, requested_by, state, engine, main_file,
		                      timeout_secs, manifest, queued_at, finished_at, duration_ms, entries)
		SELECT gen_random_uuid(), p.id, p.ws, p.owner,
		       CASE WHEN x < 0.86 THEN 'succeeded' WHEN x < 0.985 THEN 'failed' ELSE 'timed_out' END::compile_state,
		       'pdflatex', 'main.tex', 60, '{}'::jsonb, t, t + interval '3 seconds',
		       (900 + 5200 * power(random(), 3))::bigint,
		       CASE WHEN x >= 0.86 AND x < 0.985 THEN jsonb_build_array(
		         CASE (random() * 6)::int
		           WHEN 0 THEN '{"level":"error","message":"Undefined control sequence."}'::jsonb
		           WHEN 1 THEN '{"level":"error","message":"Missing $ inserted."}'::jsonb
		           WHEN 2 THEN '{"level":"error","message":"File \`tikz-cd.sty'' not found.","missing_file":"tikz-cd.sty"}'::jsonb
		           WHEN 3 THEN '{"level":"error","message":"Missing \\\\begin{document}."}'::jsonb
		           WHEN 4 THEN '{"level":"error","message":"File \`fig/results.pdf'' not found.","missing_file":"fig/results.pdf"}'::jsonb
		           ELSE '{"level":"error","message":"Extra }, or forgotten $."}'::jsonb END)
		       ELSE '[]'::jsonb END
		  FROM (SELECT p.*, random() AS x,
		               now() - make_interval(mins => (random() * 30 * 24 * 60)::int) AS t
		          FROM demo_projects p, generate_series(1, 14) n WHERE p.r2 < 0.8) p
		 WHERE t > p.joined;
		UPDATE compiles SET entries = entries || '[{"level":"error","message":"File \`biblatex.sty'' not found.","missing_file":"biblatex.sty"}]'::jsonb
		 WHERE state = 'failed' AND random() < 0.2;

		-- One person compiles all day long.
		INSERT INTO compiles (id, project_id, workspace_id, requested_by, state, engine, main_file,
		                      timeout_secs, manifest, queued_at, finished_at, duration_ms, entries)
		SELECT gen_random_uuid(), p.id, p.ws, p.owner, 'succeeded', 'lualatex', 'main.tex', 60, '{}',
		       now() - make_interval(mins => g * 3), now(), 41000, '[]'
		  FROM (SELECT * FROM demo_projects ORDER BY r1 LIMIT 1) p, generate_series(1, 310) g;

		-- Features: the assistant, chat, sharing, printed copies.
		INSERT INTO ai_usage (id, workspace_id, user_id, operation, model, cost_micro_usd, millicredits, created_at)
		SELECT gen_random_uuid(), p.ws, p.owner, 'agent', 'anthropic/claude-sonnet-4.5',
		       (2000 + random() * 40000)::bigint, 50, now() - make_interval(hours => (random() * 600)::int)
		  FROM demo_projects p, generate_series(1, 6) WHERE p.r3 < 0.46;
		INSERT INTO ai_usage (id, workspace_id, user_id, operation, model, cost_micro_usd, millicredits, created_at)
		SELECT gen_random_uuid(), p.ws, p.owner, 'agent', 'anthropic/claude-sonnet-4.5', 180000, 400,
		       now() - make_interval(mins => g * 7)
		  FROM (SELECT * FROM demo_projects ORDER BY r3 LIMIT 1) p, generate_series(1, 90) g;
		INSERT INTO chat_messages (id, project_id, author_id, body, created_at)
		SELECT gen_random_uuid(), p.id, p.owner, 'Pushed the new chapter', now() - interval '2 days'
		  FROM demo_projects p WHERE p.r2 < 0.18;
	`);

	// Abuse: throwaway sign-ups, a burst from one domain, fraud warnings.
	sql(`
		INSERT INTO blocked_email_domains (domain, reason) VALUES
		  ('fastmail-farm.example', 'Bot sign-ups, 40 in one hour');
		INSERT INTO users (id, subject, email, email_verified, display_name, created_at, banned_at, ban_reason)
		SELECT gen_random_uuid(), 'demo-ops-spam-' || g || replace(gen_random_uuid()::text, '-', ''),
		       CASE WHEN g <= 3 THEN 'user' || g || '@mailinator.com'
		            WHEN g <= 5 THEN 'free' || g || '@guerrillamail.com'
		            ELSE 'x' || g || '@fastmail-farm.example' END,
		       true, 'New user', now() - make_interval(hours => g * 9),
		       CASE WHEN g > 5 THEN now() END,
		       CASE WHEN g > 5 THEN 'Sign-up from a blocked email domain' END
		  FROM generate_series(1, 8) g;
		INSERT INTO users (id, subject, email, email_verified, display_name, created_at)
		SELECT gen_random_uuid(), 'demo-ops-burst-' || g || replace(gen_random_uuid()::text, '-', ''),
		       'student' || g || '@promo-codes.example', true, 'Student', now() - make_interval(mins => g * 11)
		  FROM generate_series(1, 12) g;
		INSERT INTO stripe_fraud_warnings (id, charge_id, fraud_type, actionable, customer_id, amount, currency, created_at)
		SELECT 'issfr_demo_' || n, 'ch_demo_' || n,
		       CASE WHEN n = 1 THEN 'made_with_stolen_card' ELSE 'unauthorized_use_of_card' END,
		       n = 1, customer, CASE WHEN n = 1 THEN 1200 ELSE 9600 END, 'eur',
		       now() - make_interval(days => (n * 4)::int)
		  FROM (SELECT stripe_customer_id AS customer, row_number() OVER (ORDER BY stripe_customer_id) AS n
		          FROM subscriptions WHERE stripe_customer_id LIKE 'cus_ops_%') s
		 WHERE n <= 2;
	`);

	// Privacy requests, flags, failed jobs.
	sql(`
		INSERT INTO privacy_requests (id, user_id, email, kind, status, source, note, created_at, due_at,
		                              completed_at, size_bytes, expires_at)
		SELECT gen_random_uuid(), u.id, u.email, k.kind, k.status, k.source, k.note,
		       now() - make_interval(days => k.age), now() - make_interval(days => k.age) + interval '30 days',
		       CASE WHEN k.status IN ('done', 'canceled') THEN now() - make_interval(days => k.age - 1) END,
		       CASE WHEN k.status = 'done' AND k.kind = 'export' THEN 48213504 END,
		       CASE WHEN k.status = 'done' AND k.kind = 'export' THEN now() + interval '4 days' END
		  FROM (VALUES (1, 'deletion', 'open', 'admin', 'Asked by email to support@, identity checked', 26),
		               (2, 'deletion', 'open', 'admin', 'Letter received on 9 December', 8),
		               (3, 'export', 'done', 'user', '', 3),
		               (4, 'export', 'canceled', 'admin', 'Duplicate of an app request', 12)) k(n, kind, status, source, note, age)
		  JOIN LATERAL (SELECT id, email FROM users WHERE subject LIKE 'demo-ops-%' AND email NOT LIKE '%mailinator%'
		                 ORDER BY created_at OFFSET k.n * 7 LIMIT 1) u ON true;
		INSERT INTO feature_flags (key, description, everyone, percent, plans) VALUES
		  ('outline_panel', 'New document outline in the side bar', false, 25, '{}'),
		  ('agent_multi_file', 'The assistant can edit several files in one turn', false, 0, '{pro,max}'),
		  ('pdf_dark_mode', 'Dark PDF preview', true, 0, '{}');
		INSERT INTO feature_flag_users (key, user_id, enabled)
		SELECT 'outline_panel', id, true FROM users WHERE subject LIKE 'demo-ops-%' ORDER BY created_at LIMIT 3;
		INSERT INTO jobs (id, kind, payload, state, attempts, last_error, finished_at) VALUES
		  (gen_random_uuid(), 'zotero.sync', '{}', 'dead', 8,
		   'Zotero answered 403: the API key was revoked', now() - interval '5 hours'),
		  (gen_random_uuid(), 'print.poll', '{}', 'dead', 8,
		   'Lulu answered 503 Service Unavailable', now() - interval '2 days');
	`);

	// Status: 90 days of checks with two bad days, and incidents.
	sql(`
		INSERT INTO status_checks (component, day, total, ok, last_ok, last_at)
		SELECT c, (now() AT TIME ZONE 'UTC')::date - d, 288,
		       CASE WHEN c = 'compile' AND d = 41 THEN 251
		            WHEN c = 'sign-in' AND d = 17 THEN 280
		            WHEN c = 'compile' AND d = 3 THEN 279
		            ELSE 288 END, true, now() - make_interval(days => d)
		  FROM unnest(ARRAY['app', 'compile', 'sign-in', 'assistant']) c, generate_series(0, 89) d;
		WITH i AS (
		  INSERT INTO status_incidents (id, title, impact, status, components, created_at, resolved_at)
		  VALUES (gen_random_uuid(), 'Compiles of large projects are slower', 'minor', 'monitoring',
		          '{compile}', now() - interval '50 minutes', NULL),
		         (gen_random_uuid(), 'Compiles failing for some projects', 'major', 'resolved',
		          '{compile}', now() - interval '3 days 4 hours', now() - interval '3 days 3 hours')
		  RETURNING id, status)
		INSERT INTO status_updates (id, incident_id, status, message, created_at)
		SELECT gen_random_uuid(), i.id, u.status, u.message, now() - make_interval(mins => u.ago)
		  FROM i, LATERAL (VALUES
		    ('monitoring', 'investigating', 'Compiles of projects over 200 pages wait longer than usual. We are looking into it.', 50),
		    ('monitoring', 'identified', 'A compile worker ran out of memory. We added a larger one.', 35),
		    ('monitoring', 'monitoring', 'Wait times are back to normal; we are watching them.', 12),
		    ('resolved', 'investigating', 'Some compiles fail with a worker error.', 4560),
		    ('resolved', 'resolved', 'A faulty worker was taken out. Compiles work again.', 4500)) u(of, status, message, ago)
		 WHERE u.of = i.status;
	`);
}

test('admin ops screenshots', async ({ page, browser }) => {
	test.setTimeout(400_000);
	sql(`UPDATE users SET deleted_at = now() WHERE deleted_at IS NULL`);
	sql(`TRUNCATE compiles, ai_usage, chat_messages, feature_flags, blocked_email_domains,
		stripe_fraud_warnings, privacy_requests, status_checks, status_incidents CASCADE`);
	sql(`DELETE FROM jobs WHERE state = 'dead'`);
	sql(`DELETE FROM app_settings WHERE key IN ('maintenance', 'signups')`);
	sql(`UPDATE system_banners SET ends_at = now() WHERE ends_at IS NULL OR ends_at > now()`);
	seed();

	const shot = async (name: string, fullPage = false) => {
		await page.evaluate(() => window.scrollTo(0, 0));
		await page.screenshot({ path: `${dir}/${name}.png`, fullPage });
	};

	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(someone('ops'));
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Today' })).toBeVisible();
	await expect(
		page.getByText(/privacy requests? to answer|past the 30-day deadline/)
	).toBeVisible();
	await page.getByText(/early fraud warning/).scrollIntoViewIfNeeded();
	await page.screenshot({ path: `${dir}/today-operations.png` });

	await page.getByRole('link', { name: 'Product usage' }).click();
	await expect(page.getByText('Who comes back, by week of sign-up')).toBeVisible();
	await shot('product-usage', true);

	await page.getByRole('link', { name: 'Feature flags' }).click();
	await page.getByRole('row', { name: /outline_panel/ }).click();
	await expect(page.getByRole('heading', { name: 'outline_panel' })).toBeVisible();
	await shot('feature-flags');

	await page.getByRole('link', { name: 'Background jobs' }).click();
	await expect(page.getByText('Zotero answered 403')).toBeVisible();
	await shot('background-jobs', true);

	await page.getByRole('link', { name: 'Abuse and fraud' }).click();
	await expect(page.getByText('Stolen card')).toBeVisible();
	await shot('abuse-and-fraud', true);

	await page.getByRole('link', { name: 'Privacy requests' }).click();
	await expect(page.getByText(/days left/).first()).toBeVisible();
	await shot('privacy-requests');
	await page.getByRole('button', { name: 'Erase' }).first().click();
	await expect(page.getByRole('dialog')).toBeVisible();
	await shot('privacy-erase-confirm');
	await page.keyboard.press('Escape');

	await page.getByRole('link', { name: 'Status and maintenance' }).click();
	await expect(page.getByText('Compiles of large projects are slower').first()).toBeVisible();
	await shot('status-admin', true);

	// The public page, signed out.
	const anon = await browser.newContext({
		viewport: { width: 1280, height: 900 },
		deviceScaleFactor: 2
	});
	const visitor = await anon.newPage();
	await visitor.goto('/status');
	await expect(visitor.getByText('Compiles of large projects are slower').first()).toBeVisible();
	await visitor.screenshot({ path: `${dir}/status-public.png`, fullPage: true });

	// Maintenance: the banner in the app.
	const person = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const app = await person.newPage();
	const user = someone('ines');
	await signIn(app, user);
	await page
		.getByLabel('Message in the banner')
		.fill(
			'Database upgrade in progress: you can read your projects, saving is paused for about 5 minutes.'
		);
	await page.getByRole('button', { name: 'Start maintenance' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Start maintenance' }).click();
	try {
		await expect(page.getByRole('button', { name: 'End maintenance' })).toBeVisible();
		await shot('maintenance-on');
		await app.reload();
		await expect(app.getByText('Database upgrade in progress')).toBeVisible();
		await app.screenshot({ path: `${dir}/app-maintenance-banner.png` });
	} finally {
		await page.getByRole('button', { name: 'End maintenance' }).click();
		await page.getByRole('dialog').getByRole('button', { name: 'End maintenance' }).click();
		await expect(page.getByRole('button', { name: 'Start maintenance' })).toBeVisible();
	}

	// "Your data" in the app, with a copy ready.
	sql(`UPDATE users SET display_name = 'Inès Rousseau' WHERE email = '${user}@example.com'`);
	sql(`INSERT INTO privacy_requests (id, user_id, email, kind, status, source, created_at, completed_at,
		size_bytes, expires_at, blob_sha256)
		SELECT gen_random_uuid(), id, email, 'export', 'done', 'user', now() - interval '2 hours',
		now() - interval '2 hours', 18874368, now() + interval '7 days', NULL
		FROM users WHERE email = '${user}@example.com'`);
	await app.goto('/account/privacy');
	await expect(app.getByRole('heading', { name: 'Get a copy of your data' })).toBeVisible();
	await app.screenshot({ path: `${dir}/app-your-data.png` });
});
