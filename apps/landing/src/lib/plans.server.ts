// Plans for the pricing page, read from the API at build time
// (`TEXINK_API_URL`, e.g. https://app.tex.ink), so prices change with a
// rebuild. Without it, or if the API is down, the build uses the plans
// below, which match the seeded defaults.

export interface Plan {
	plan: string;
	display_name: string;
	per_seat: boolean;
	price_monthly_cents: number;
	price_annual_monthly_cents: number;
	max_projects: number | null;
	collaborators_per_project: number | null;
	history_days: number | null;
	storage_bytes: number;
	ai_credits_monthly: number;
	images_monthly: number;
	compile_timeout_secs: number;
	github_sync: boolean;
	zotero: boolean;
	mcp_write: boolean;
	team_features: boolean;
}

const GB = 1024 ** 3;

const FALLBACK: Plan[] = [
	{
		plan: 'free',
		display_name: 'Free',
		per_seat: false,
		price_monthly_cents: 0,
		price_annual_monthly_cents: 0,
		max_projects: null,
		collaborators_per_project: 1,
		history_days: 7,
		storage_bytes: 0.5 * GB,
		ai_credits_monthly: 100,
		images_monthly: 5,
		compile_timeout_secs: 20,
		github_sync: false,
		zotero: true,
		mcp_write: false,
		team_features: false
	},
	{
		plan: 'pro',
		display_name: 'Pro',
		per_seat: false,
		price_monthly_cents: 3000,
		price_annual_monthly_cents: 2400,
		max_projects: null,
		collaborators_per_project: null,
		history_days: null,
		storage_bytes: 20 * GB,
		ai_credits_monthly: 2000,
		images_monthly: 100,
		compile_timeout_secs: 240,
		github_sync: true,
		zotero: true,
		mcp_write: true,
		team_features: false
	},
	{
		plan: 'max',
		display_name: 'Max',
		per_seat: false,
		price_monthly_cents: 5500,
		price_annual_monthly_cents: 4400,
		max_projects: null,
		collaborators_per_project: null,
		history_days: null,
		storage_bytes: 100 * GB,
		ai_credits_monthly: 5000,
		images_monthly: 200,
		compile_timeout_secs: 600,
		github_sync: true,
		zotero: true,
		mcp_write: true,
		team_features: false
	},
	{
		plan: 'team',
		display_name: 'Team',
		per_seat: true,
		price_monthly_cents: 10000,
		price_annual_monthly_cents: 8000,
		max_projects: null,
		collaborators_per_project: null,
		history_days: null,
		storage_bytes: 50 * GB,
		ai_credits_monthly: 3000,
		images_monthly: 150,
		compile_timeout_secs: 600,
		github_sync: true,
		zotero: true,
		mcp_write: true,
		team_features: true
	}
];

export async function plans(fetcher: typeof fetch): Promise<Plan[]> {
	const api = process.env.TEXINK_API_URL;
	if (!api) return FALLBACK;
	try {
		const response = await fetcher(`${api.replace(/\/$/, '')}/api/v1/plans`);
		if (!response.ok) throw new Error(`HTTP ${response.status}`);
		const list = (await response.json()) as Plan[];
		return list.length > 0 ? list : FALLBACK;
	} catch (error) {
		console.warn(`plans: using the built-in list (${String(error)})`);
		return FALLBACK;
	}
}
