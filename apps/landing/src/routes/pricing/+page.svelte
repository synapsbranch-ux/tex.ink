<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import InfinityIcon from '@lucide/svelte/icons/infinity';
	import { Button, cn } from '@texink/ui';

	import type { LifetimeTier, Plan } from '#lib/plans.server.ts';
	import Seo from '#lib/seo.svelte';
	import { APP_URL, CONTACT_EMAIL, money, START_URL } from '#lib/site.ts';

	let { data } = $props();
	let annual = $state(true);

	const GB = 1024 ** 3;
	const storage = (bytes: number) =>
		bytes >= GB ? `${Math.round(bytes / GB)} GB` : `${Math.round(bytes / 1024 ** 2)} MB`;

	function lines(p: Plan): string[] {
		const out = [
			p.max_projects == null ? 'Unlimited projects' : `${p.max_projects} projects`,
			p.collaborators_per_project == null
				? 'Unlimited collaborators'
				: `${p.collaborators_per_project} collaborator per project`,
			`${storage(p.storage_bytes)} of storage${p.per_seat ? ' per seat' : ''}`,
			p.history_days == null ? 'Full version history' : `${p.history_days} days of history`,
			`${p.ai_credits_monthly.toLocaleString('en-US')} AI credits a month`,
			`${p.images_monthly} AI images a month`,
			`Compiles up to ${p.compile_timeout_secs >= 60 ? `${p.compile_timeout_secs / 60} min` : `${p.compile_timeout_secs} s`}`
		];
		if (p.zotero) out.push('Zotero citations');
		if (p.github_sync) out.push('GitHub sync');
		if (p.mcp_write) out.push('Edit from Claude, Cursor and other MCP clients');
		if (p.team_features) out.push('Shared workspace, roles and admin');
		return out;
	}

	const price = (p: Plan) => (annual ? p.price_annual_monthly_cents : p.price_monthly_cents);
	const featured = 'pro';

	function lifetimeLines(t: LifetimeTier): string[] {
		return [
			t.seats === 1 ? 'For you alone' : `Up to ${t.seats} people in one team`,
			'Every Pro feature, and every future update',
			`${storage(t.storage_bytes)} of storage`,
			`${t.ai_credits_monthly.toLocaleString('en-US')} AI credits a month${t.seats > 1 ? ' per person' : ''}`,
			'Unlimited AI with your own key',
			...(t.team_features ? ['Shared team workspace'] : []),
			...(t.priority_support ? ['Priority support'] : [])
		];
	}
</script>

<Seo
	title="Pricing"
	description="TexInk is free to start. Pro and Max add unlimited collaborators, more AI, GitHub sync and longer compiles; Team adds a shared workspace."
/>

<section class="mx-auto max-w-6xl px-4 py-16 sm:px-6">
	<div class="text-center">
		<h1 class="text-4xl font-semibold tracking-tight sm:text-5xl">Pricing</h1>
		<p class="text-muted-foreground mx-auto mt-3 max-w-xl text-lg">
			Free to start. Upgrade when you need more people, more AI or longer compiles.
		</p>
		<div
			class="bg-muted mt-8 inline-flex rounded-lg p-1"
			role="radiogroup"
			aria-label="Billing period"
		>
			{#each [{ v: false, l: 'Monthly' }, { v: true, l: 'Yearly, save 20%' }] as option (option.l)}
				<button
					type="button"
					role="radio"
					aria-checked={annual === option.v}
					class={cn(
						'rounded-md px-3 py-1.5 text-sm font-medium transition-colors',
						annual === option.v
							? 'bg-background shadow-sm'
							: 'text-muted-foreground hover:text-foreground'
					)}
					onclick={() => (annual = option.v)}
				>
					{option.l}
				</button>
			{/each}
		</div>
	</div>

	<ul class="mt-12 grid gap-5 md:grid-cols-2 lg:grid-cols-4">
		{#each data.plans as p (p.plan)}
			<li
				class={cn(
					'flex flex-col rounded-xl border p-6',
					p.plan === featured && 'border-primary ring-primary/20 shadow-sm ring-4'
				)}
			>
				<div class="flex items-center justify-between gap-2">
					<h2 class="font-semibold">{p.display_name}</h2>
					{#if p.plan === featured}
						<span class="bg-primary/10 text-primary rounded-full px-2 py-0.5 text-xs font-medium">
							Most popular
						</span>
					{/if}
				</div>
				<p class="mt-4 flex items-baseline gap-1">
					<span class="text-4xl font-semibold tracking-tight">{money(price(p))}</span>
					<span class="text-muted-foreground text-sm">
						{price(p) === 0 ? 'forever' : p.per_seat ? 'per seat / month' : '/ month'}
					</span>
				</p>
				<p class="text-muted-foreground mt-1 h-5 text-xs">
					{#if price(p) > 0 && annual}Billed {money(p.price_annual_monthly_cents * 12)} a year{/if}
				</p>
				<Button
					class="mt-5"
					variant={p.plan === featured ? 'default' : 'outline'}
					href={price(p) === 0 ? START_URL : `${APP_URL}/account/plan`}
				>
					{price(p) === 0 ? 'Start writing' : `Choose ${p.display_name}`}
				</Button>
				<ul class="mt-6 grid gap-2.5 text-sm">
					{#each lines(p) as line (line)}
						<li class="flex gap-2">
							<CheckIcon class="text-primary mt-0.5 size-4 shrink-0" />
							<span>{line}</span>
						</li>
					{/each}
				</ul>
			</li>
		{/each}
	</ul>

	<section id="lifetime" class="mt-20 scroll-mt-20 rounded-2xl border p-6 sm:p-10">
		<div class="text-center">
			<p
				class="bg-primary/10 text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium"
			>
				<InfinityIcon class="size-3.5" />
				Lifetime deal · {data.lifetime.cap.toLocaleString('en-US')} licences only
			</p>
			<h2 class="mt-4 text-3xl font-semibold tracking-tight sm:text-4xl">
				Pay once, write LaTeX forever.
			</h2>
			<p class="text-muted-foreground mx-auto mt-3 max-w-xl">
				No subscription. Every update included, AI credits every month, and {data.lifetime
					.refund_days} days to change your mind.
			</p>
		</div>
		<ul class="mt-10 grid gap-5 md:grid-cols-3">
			{#each data.lifetime.tiers as t (t.tier)}
				<li
					class={cn(
						'flex flex-col rounded-xl border p-6',
						t.tier === 'duo' && 'border-primary ring-primary/20 shadow-sm ring-4'
					)}
				>
					<div class="flex items-center justify-between gap-2">
						<h3 class="font-semibold">{t.name}</h3>
						{#if t.tier === 'duo'}
							<span class="bg-primary/10 text-primary rounded-full px-2 py-0.5 text-xs font-medium">
								Best value
							</span>
						{/if}
					</div>
					<p class="mt-4 flex items-baseline gap-1">
						<span class="text-4xl font-semibold tracking-tight">{money(t.price_cents)}</span>
						<span class="text-muted-foreground text-sm">once</span>
					</p>
					<p class="text-muted-foreground mt-1 text-xs">
						{t.seats === 1 ? '1 seat' : `${t.seats} seats`}
					</p>
					<Button
						class="mt-5"
						variant={t.tier === 'duo' ? 'default' : 'outline'}
						href={`${APP_URL}/account/plan#lifetime`}
					>
						Get {t.name}
					</Button>
					<ul class="mt-6 grid gap-2.5 text-sm">
						{#each lifetimeLines(t) as line (line)}
							<li class="flex gap-2">
								<CheckIcon class="text-primary mt-0.5 size-4 shrink-0" />
								<span>{line}</span>
							</li>
						{/each}
					</ul>
				</li>
			{/each}
		</ul>
		<p class="text-muted-foreground mt-6 text-center text-sm">
			Licences stack on a team, up to {data.lifetime.max_seats} people. Upgrade later by paying only the
			difference.
			<a class="text-primary hover:underline" href="/terms#lifetime">Read the licence terms</a>.
		</p>
	</section>

	<div class="mx-auto mt-20 max-w-3xl">
		<h2 class="text-2xl font-semibold tracking-tight">Questions</h2>
		<dl class="mt-6 grid gap-6">
			<div>
				<dt class="font-medium">What is an AI credit?</dt>
				<dd class="text-muted-foreground mt-1">
					Credits pay for the assistant, by what each request costs the model provider. A short fix
					uses a few credits; a long agent session uses more. Your balance shows in the editor.
				</dd>
			</div>
			<div>
				<dt class="font-medium">Can I use my own AI key?</dt>
				<dd class="text-muted-foreground mt-1">
					Yes. Add an OpenRouter key in your account and the assistant bills it directly, without
					using your credits or image quota.
				</dd>
			</div>
			<div>
				<dt class="font-medium">What does “lifetime” mean?</dt>
				<dd class="text-muted-foreground mt-1">
					For as long as TexInk runs, with no further payment. You get every update to your tier, AI
					credits every month, and a full refund within {data.lifetime.refund_days} days if it is not
					for you. If TexInk ever closes, you can export all your projects.
				</dd>
			</div>
			<div>
				<dt class="font-medium">Is the AI unlimited on a lifetime licence?</dt>
				<dd class="text-muted-foreground mt-1">
					You get AI credits every month. Add your own OpenRouter key for unlimited use at the
					provider's price.
				</dd>
			</div>
			<div>
				<dt class="font-medium">How are printed copies paid?</dt>
				<dd class="text-muted-foreground mt-1">
					Separately, on any plan. You see the price, with shipping, before paying with Stripe.
				</dd>
			</div>
			<div>
				<dt class="font-medium">Do you offer plans for universities?</dt>
				<dd class="text-muted-foreground mt-1">
					Yes. <a class="text-primary hover:underline" href="mailto:{CONTACT_EMAIL}">Write to us</a> for
					institution licences and invoicing.
				</dd>
			</div>
		</dl>
	</div>
</section>
