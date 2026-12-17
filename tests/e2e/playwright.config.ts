import { defineConfig, devices } from '@playwright/test';

const root = new URL('../..', import.meta.url).pathname;
const serverPort = 8090;
const oidcPort = 4455;
const openrouterPort = 4466;
const githubPort = 4477;
const zoteroPort = 4488;
const stripePort = 4499;
const luluPort = 4500;
const resendPort = 4501;
const resend = { apiKey: 're_e2e', webhookSecret: 'whsec_ZTJlLXJlc2VuZC13ZWJob29rLXNlY3JldA==' };
const github = {
	clientId: 'Iv1.texink-e2e',
	clientSecret: 'e2e-github-client-secret',
	webhookSecret: 'e2e-github-webhook-secret'
};
const workerKey = 'e2e-worker-key-that-is-long-enough-123';

export default defineConfig({
	testDir: './specs',
	globalSetup: './global-setup.ts',
	fullyParallel: false,
	workers: 1,
	retries: 0,
	reporter: process.env.CI ? [['list'], ['github']] : 'list',
	use: {
		baseURL: `http://127.0.0.1:${serverPort}`,
		trace: 'off',
		// Use a browser already on the machine when one is named.
		launchOptions: process.env.PW_CHROMIUM_PATH
			? { executablePath: process.env.PW_CHROMIUM_PATH }
			: {}
	},
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
	webServer: [
		{
			command: 'node fake-oidc.mjs',
			url: `http://127.0.0.1:${oidcPort}/.well-known/openid-configuration`,
			env: { FAKE_OIDC_PORT: String(oidcPort), FAKE_OIDC_AUDIENCE: 'texink-e2e' },
			reuseExistingServer: !process.env.CI
		},
		{
			command: 'node fake-openrouter.mjs',
			wait: { stdout: /fake OpenRouter on/ },
			env: { FAKE_OPENROUTER_PORT: String(openrouterPort) },
			reuseExistingServer: !process.env.CI
		},
		{
			command: 'node fake-github.mjs',
			wait: { stdout: /fake GitHub on/ },
			env: {
				FAKE_GITHUB_PORT: String(githubPort),
				FAKE_GITHUB_CLIENT_ID: github.clientId,
				FAKE_GITHUB_CLIENT_SECRET: github.clientSecret,
				FAKE_GITHUB_CALLBACK: `http://127.0.0.1:${serverPort}/api/v1/integrations/github/callback`,
				FAKE_GITHUB_WEBHOOK_URL: `http://127.0.0.1:${serverPort}/api/v1/integrations/github/webhook`,
				FAKE_GITHUB_WEBHOOK_SECRET: github.webhookSecret
			},
			reuseExistingServer: !process.env.CI
		},
		{
			command: 'node fake-zotero.mjs',
			wait: { stdout: /fake Zotero on/ },
			env: {
				FAKE_ZOTERO_PORT: String(zoteroPort),
				FAKE_ZOTERO_CLIENT_KEY: 'e2e-zotero-client',
				FAKE_ZOTERO_CLIENT_SECRET: 'e2e-zotero-secret'
			},
			reuseExistingServer: !process.env.CI
		},
		{
			command: 'node fake-stripe.mjs',
			wait: { stdout: /fake Stripe on/ },
			env: {
				FAKE_STRIPE_PORT: String(stripePort),
				FAKE_STRIPE_SECRET_KEY: 'sk_test_e2e',
				FAKE_STRIPE_WEBHOOK_SECRET: 'whsec_e2e',
				FAKE_STRIPE_WEBHOOK_URL: `http://127.0.0.1:${serverPort}/api/v1/integrations/stripe/webhook`
			},
			reuseExistingServer: !process.env.CI
		},
		{
			command: 'node fake-lulu.mjs',
			wait: { stdout: /fake Lulu on/ },
			env: {
				FAKE_LULU_PORT: String(luluPort),
				FAKE_LULU_CLIENT_KEY: 'e2e-lulu-key',
				FAKE_LULU_CLIENT_SECRET: 'e2e-lulu-secret',
				FAKE_LULU_WEBHOOK_URL: `http://127.0.0.1:${serverPort}/api/v1/integrations/lulu/webhook`
			},
			reuseExistingServer: !process.env.CI
		},
		{
			command: 'node fake-resend.mjs',
			wait: { stdout: /fake Resend on/ },
			env: {
				FAKE_RESEND_PORT: String(resendPort),
				FAKE_RESEND_API_KEY: resend.apiKey,
				FAKE_RESEND_WEBHOOK_SECRET: resend.webhookSecret,
				FAKE_RESEND_WEBHOOK_URL: `http://127.0.0.1:${serverPort}/api/v1/integrations/support/inbound`
			},
			reuseExistingServer: !process.env.CI
		},
		{
			// The server serves the built web app (apps/web/build), the admin
			// console (apps/admin/build, at /admin) and the API.
			command: process.env.E2E_SERVER_BIN
				? `${process.env.E2E_SERVER_BIN} --migrate`
				: 'cargo run -q -p texink-server -- --migrate',
			cwd: root,
			url: `http://127.0.0.1:${serverPort}/health`,
			timeout: 300_000,
			reuseExistingServer: !process.env.CI,
			env: {
				TEXINK_CONFIG: '/nonexistent/texink.toml',
				TEXINK_SERVER__BIND: `127.0.0.1:${serverPort}`,
				TEXINK_SERVER__PUBLIC_URL: `http://127.0.0.1:${serverPort}`,
				TEXINK_SERVER__WEB_DIR: `${root}apps/web/build`,
				TEXINK_SERVER__ADMIN_DIR: `${root}apps/admin/build`,
				TEXINK_AUTH__ISSUER: `http://127.0.0.1:${oidcPort}`,
				TEXINK_AUTH__AUDIENCES: '["texink-e2e"]',
				TEXINK_AUTH__WEB_CLIENT_ID: 'texink-web',
				TEXINK_AUTH__MANAGEMENT_TOKEN: 'zitadel-e2e',
				TEXINK_AUTH__DNS_RESOLVER_URL: `http://127.0.0.1:${oidcPort}/dns-query`,
				TEXINK_DATABASE__URL:
					process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink',
				TEXINK_STORAGE__BACKEND: 'local',
				TEXINK_STORAGE__LOCAL_PATH: '/tmp/texink-e2e-storage',
				TEXINK_COMPILE__WORKER_KEY: workerKey,
				TEXINK_AI__OPENROUTER_API_KEY: 'e2e-openrouter-key',
				TEXINK_AI__OPENROUTER_BASE_URL: `http://127.0.0.1:${openrouterPort}/api/v1`,
				TEXINK_AI__SMALL_MODEL: 'anthropic/claude-haiku-5.5',
				TEXINK_AI__LARGE_MODEL: 'anthropic/claude-opus-5.5',
				TEXINK_GITHUB__APP_SLUG: 'texink-e2e',
				TEXINK_GITHUB__CLIENT_ID: github.clientId,
				TEXINK_GITHUB__CLIENT_SECRET: github.clientSecret,
				TEXINK_GITHUB__WEBHOOK_SECRET: github.webhookSecret,
				TEXINK_GITHUB__API_URL: `http://127.0.0.1:${githubPort}/api`,
				TEXINK_GITHUB__WEB_URL: `http://127.0.0.1:${githubPort}`,
				TEXINK_ZOTERO__CLIENT_KEY: 'e2e-zotero-client',
				TEXINK_ZOTERO__CLIENT_SECRET: 'e2e-zotero-secret',
				TEXINK_ZOTERO__API_URL: `http://127.0.0.1:${zoteroPort}`,
				TEXINK_ZOTERO__WEB_URL: `http://127.0.0.1:${zoteroPort}`,
				TEXINK_BILLING__STRIPE_SECRET_KEY: 'sk_test_e2e',
				TEXINK_BILLING__STRIPE_WEBHOOK_SECRET: 'whsec_e2e',
				TEXINK_BILLING__STRIPE_API_URL: `http://127.0.0.1:${stripePort}`,
				TEXINK_PRINT__CLIENT_KEY: 'e2e-lulu-key',
				TEXINK_PRINT__CLIENT_SECRET: 'e2e-lulu-secret',
				TEXINK_PRINT__API_URL: `http://127.0.0.1:${luluPort}`,
				TEXINK_MAIL__FILE_DIR: '/tmp/texink-e2e-mail',
				TEXINK_SUPPORT__ADDRESS: 'support@texink.test',
				TEXINK_SUPPORT__INBOUND_SECRET: resend.webhookSecret,
				TEXINK_SUPPORT__RESEND_API_KEY: resend.apiKey,
				TEXINK_SUPPORT__RESEND_API_URL: `http://127.0.0.1:${resendPort}`,
				TEXINK_SUPPORT__NOTIFY_EMAIL: 'team@texink.test',
				SQLX_OFFLINE: 'true',
				NO_PROXY: '127.0.0.1,localhost'
			}
		},
		{
			// A compile worker with latexmk, dialing the server like in production.
			command: process.env.E2E_COMPILER_BIN
				? `${process.env.E2E_COMPILER_BIN} --cache-dir /tmp/texink-e2e-cache`
				: 'cargo run -q -p texink-compiler -- --cache-dir /tmp/texink-e2e-cache',
			cwd: root,
			wait: { stdout: /texink-compiler starting/ },
			timeout: 300_000,
			reuseExistingServer: !process.env.CI,
			env: {
				TEXINK_COMPILER_SERVER_URL: `http://127.0.0.1:${serverPort}`,
				TEXINK_COMPILER_KEY: workerKey,
				TEXINK_COMPILER_NAME: 'e2e',
				NO_PROXY: '127.0.0.1,localhost'
			}
		}
	]
});
