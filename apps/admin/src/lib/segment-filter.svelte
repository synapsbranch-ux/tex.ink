<script lang="ts">
	import { Input, Label } from '@texink/ui';

	import { cleanFilter, HEALTH_LABEL, type SegmentFilter } from './crm.ts';
	import Select from './ui/select.svelte';

	interface Props {
		/** The starting filter; wrap the component in `{#key}` to load another. */
		initial: SegmentFilter;
		/** Plan names to pick from. */
		plans: string[];
		onChange: (filter: SegmentFilter) => void;
	}

	let { initial, plans, onChange }: Props = $props();
	const id = $props.id();

	type Tri = '' | 'yes' | 'no';
	const tri = (v: boolean | null | undefined): Tri =>
		v === true ? 'yes' : v === false ? 'no' : '';
	const fromTri = (v: Tri) => (v === 'yes' ? true : v === 'no' ? false : null);
	const num = (v: number | null | undefined) => (v == null ? '' : String(v));
	const toNum = (v: string | number) => {
		const n = Number(v);
		return v === '' || v === null || !Number.isFinite(n) || n < 0 ? null : Math.floor(n);
	};

	// Local copies the controls bind to; the parent gets a clean filter on every change.
	// svelte-ignore state_referenced_locally
	const start = initial;
	let q = $state(start.q ?? '');
	let chosenPlans = $state<string[]>(start.plans ?? []);
	let health = $state<string[]>(start.health ?? []);
	let paying = $state<Tri>(tri(start.paying));
	let news = $state<Tri>(tri(start.product_news));
	let canceling = $state<Tri>(tri(start.canceling));
	let openTicket = $state<Tri>(tri(start.open_ticket));
	let joinedWithin = $state(num(start.joined_within_days));
	let joinedBefore = $state(num(start.joined_more_than_days));
	let activeWithin = $state(num(start.active_within_days));
	let inactiveFor = $state(num(start.inactive_for_days));
	let domain = $state(start.email_domain ?? '');
	let country = $state(start.country ?? '');

	const filter = $derived(
		cleanFilter({
			q: q.trim() || null,
			plans: chosenPlans,
			health,
			paying: fromTri(paying),
			product_news: fromTri(news),
			canceling: fromTri(canceling),
			open_ticket: fromTri(openTicket),
			joined_within_days: toNum(joinedWithin),
			joined_more_than_days: toNum(joinedBefore),
			active_within_days: toNum(activeWithin),
			inactive_for_days: toNum(inactiveFor),
			email_domain: domain.trim().replace(/^@/, '').toLowerCase() || null,
			country: country.trim().toUpperCase() || null
		})
	);

	let last = '';
	$effect(() => {
		const json = JSON.stringify(filter);
		if (json === last) return;
		last = json;
		onChange(filter);
	});

	function toggle(list: string[], value: string): string[] {
		return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
	}
</script>

<div class="grid gap-4" role="group" aria-label="Filters">
	<div class="grid gap-1.5">
		<Label for="{id}-q">Name or email contains</Label>
		<Input id="{id}-q" placeholder="ada, @univ.edu…" bind:value={q} />
	</div>

	<fieldset class="grid gap-1.5">
		<legend class="mb-1.5 text-sm font-medium">Plan</legend>
		<div class="flex flex-wrap gap-1.5">
			{#each plans as plan (plan)}
				<button
					type="button"
					aria-pressed={chosenPlans.includes(plan)}
					class="aria-pressed:bg-primary aria-pressed:text-primary-foreground aria-pressed:border-primary hover:bg-muted rounded-full border px-2.5 py-0.5 text-xs capitalize"
					onclick={() => (chosenPlans = toggle(chosenPlans, plan))}
				>
					{plan}
				</button>
			{/each}
		</div>
	</fieldset>

	<fieldset class="grid gap-1.5">
		<legend class="mb-1.5 text-sm font-medium">Account health</legend>
		<div class="flex flex-wrap gap-1.5">
			{#each Object.entries(HEALTH_LABEL) as [value, label] (value)}
				<button
					type="button"
					aria-pressed={health.includes(value)}
					class="aria-pressed:bg-primary aria-pressed:text-primary-foreground aria-pressed:border-primary hover:bg-muted rounded-full border px-2.5 py-0.5 text-xs"
					onclick={() => (health = toggle(health, value))}
				>
					{label}
				</button>
			{/each}
		</div>
	</fieldset>

	<div class="grid grid-cols-2 gap-3">
		<div class="grid gap-1.5">
			<Label for="{id}-paying">Paying</Label>
			<Select id="{id}-paying" bind:value={paying}>
				<option value="">Any</option>
				<option value="yes">Paying</option>
				<option value="no">Not paying</option>
			</Select>
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-cancel">Cancelling</Label>
			<Select id="{id}-cancel" bind:value={canceling}>
				<option value="">Any</option>
				<option value="yes">Cancelling</option>
				<option value="no">Not cancelling</option>
			</Select>
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-news">Product news</Label>
			<Select id="{id}-news" bind:value={news}>
				<option value="">Any</option>
				<option value="yes">Agreed</option>
				<option value="no">Not agreed</option>
			</Select>
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-ticket">Support</Label>
			<Select id="{id}-ticket" bind:value={openTicket}>
				<option value="">Any</option>
				<option value="yes">Waiting on us</option>
				<option value="no">Nothing open</option>
			</Select>
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-joined-within">Joined in the last … days</Label>
			<Input id="{id}-joined-within" type="number" min="0" bind:value={joinedWithin} />
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-joined-before">Joined over … days ago</Label>
			<Input id="{id}-joined-before" type="number" min="0" bind:value={joinedBefore} />
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-active">Active in the last … days</Label>
			<Input id="{id}-active" type="number" min="0" bind:value={activeWithin} />
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-inactive">Inactive for … days</Label>
			<Input id="{id}-inactive" type="number" min="0" bind:value={inactiveFor} />
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-domain">Email domain</Label>
			<Input id="{id}-domain" placeholder="univ.edu" bind:value={domain} />
		</div>
		<div class="grid gap-1.5">
			<Label for="{id}-country">Country (billing)</Label>
			<Input id="{id}-country" placeholder="FR" maxlength={2} bind:value={country} />
		</div>
	</div>
</div>
