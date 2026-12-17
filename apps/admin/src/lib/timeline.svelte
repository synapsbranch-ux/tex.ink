<script lang="ts">
	import ActivityIcon from '@lucide/svelte/icons/activity';
	import BotIcon from '@lucide/svelte/icons/bot';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
	import ShieldAlertIcon from '@lucide/svelte/icons/shield-alert';
	import ShieldIcon from '@lucide/svelte/icons/shield';
	import TrendingUpIcon from '@lucide/svelte/icons/trending-up';
	import Undo2Icon from '@lucide/svelte/icons/undo-2';
	import UserIcon from '@lucide/svelte/icons/user';
	import UsersIcon from '@lucide/svelte/icons/users';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Button, Skeleton, cn } from '@texink/ui';
	import type { Component } from 'svelte';

	import { formatDate } from './format.ts';
	import { formatMoney, formatSignedMoney } from './money.ts';
	import { message, session } from './session.svelte.ts';

	/** A workspace's history, newest first, grouped by day. */
	let { workspace }: { workspace: string } = $props();

	let events = $state<Schema<'TimelineEvent'>[] | null>(null);
	let error = $state<string | null>(null);
	let filter = $state<'all' | 'money' | 'product' | 'admin'>('all');

	$effect(() => {
		session.api
			.GET('/api/v1/admin/workspaces/{id}/timeline', {
				params: { path: { id: workspace }, query: { limit: 300 } }
			})
			.then(({ data }) => {
				events = data ?? [];
				error = null;
			})
			.catch((e) => (error = message(e)));
	});

	const ICONS: Record<string, Component> = {
		account: UserIcon,
		activity: ActivityIcon,
		project: FolderPlusIcon,
		compile: FileTextIcon,
		ai: BotIcon,
		team: UsersIcon,
		billing: TrendingUpIcon,
		payment: CreditCardIcon,
		refund: Undo2Icon,
		dispute: ShieldAlertIcon,
		admin: ShieldIcon
	};
	const GROUPS: Record<string, string[]> = {
		money: ['billing', 'payment', 'refund', 'dispute'],
		product: ['activity', 'project', 'compile', 'ai', 'team', 'account'],
		admin: ['admin', 'account']
	};

	const shown = $derived(
		(events ?? []).filter((e) => filter === 'all' || GROUPS[filter]?.includes(e.kind))
	);
	const days = $derived.by(() => {
		const out: { day: string; items: Schema<'TimelineEvent'>[] }[] = [];
		for (const e of shown) {
			const day = e.at.slice(0, 10);
			const last = out.at(-1);
			if (last?.day === day) last.items.push(e);
			else out.push({ day, items: [e] });
		}
		return out;
	});

	function amount(e: Schema<'TimelineEvent'>): string | null {
		if (e.amount === null || e.amount === undefined) return null;
		return e.kind === 'billing'
			? `${formatSignedMoney(e.amount, e.currency ?? 'usd')} MRR`
			: formatMoney(e.amount, e.currency ?? 'usd');
	}
</script>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !events}
	<Skeleton class="h-64" />
{:else}
	<div class="mb-3 flex flex-wrap gap-1" role="group" aria-label="Show">
		{#each [['all', 'Everything'], ['money', 'Money'], ['product', 'Product use'], ['admin', 'Admin']] as const as [value, label] (value)}
			<Button
				size="sm"
				variant={filter === value ? 'secondary' : 'ghost'}
				class="h-7 text-xs"
				aria-pressed={filter === value}
				onclick={() => (filter = value)}
			>
				{label}
			</Button>
		{/each}
	</div>
	{#if days.length === 0}
		<p class="text-muted-foreground text-sm">Nothing here yet.</p>
	{/if}
	<ol class="space-y-5">
		{#each days as d (d.day)}
			<li>
				<h4 class="text-muted-foreground mb-2 text-xs font-medium">
					{formatDate(`${d.day}T12:00:00Z`)}
				</h4>
				<ul class="border-border ml-2 space-y-2 border-l pl-4">
					{#each d.items as e, i (i)}
						{@const Icon = ICONS[e.kind] ?? ActivityIcon}
						<li class="relative">
							<span
								class={cn(
									'bg-background absolute top-0.5 -left-[1.6rem] grid size-5 place-items-center rounded-full border',
									e.alert && 'border-destructive text-destructive'
								)}
							>
								<Icon class="size-3" />
							</span>
							<div class="flex flex-wrap items-baseline justify-between gap-x-3 text-sm">
								<span
									class={cn('font-medium first-letter:uppercase', e.alert && 'text-destructive')}
								>
									{#if e.kind === 'project' && e.link}
										{e.title}:
										<a
											class="font-normal hover:underline"
											href={resolve('/projects/[id]', { id: e.link })}
										>
											{e.detail}
										</a>
									{:else if e.link?.startsWith('http')}
										<a class="hover:underline" href={e.link} target="_blank" rel="noreferrer">
											{e.title}
										</a>
									{:else}
										{e.title}
									{/if}
								</span>
								{#if amount(e)}<span class="tabular-nums">{amount(e)}</span>{/if}
							</div>
							{#if e.detail && e.kind !== 'project'}
								<p class="text-muted-foreground text-xs">{e.detail}</p>
							{/if}
						</li>
					{/each}
				</ul>
			</li>
		{/each}
	</ol>
{/if}
