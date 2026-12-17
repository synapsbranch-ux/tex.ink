<script lang="ts">
	import PrinterIcon from '@lucide/svelte/icons/printer';
	import LifeBuoyIcon from '@lucide/svelte/icons/life-buoy';
	import AtSignIcon from '@lucide/svelte/icons/at-sign';
	import BellIcon from '@lucide/svelte/icons/bell';
	import CheckCheckIcon from '@lucide/svelte/icons/check-check';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import CrownIcon from '@lucide/svelte/icons/crown';
	import FileDiffIcon from '@lucide/svelte/icons/file-diff';
	import MailIcon from '@lucide/svelte/icons/mail';
	import SettingsIcon from '@lucide/svelte/icons/settings';
	import ShieldIcon from '@lucide/svelte/icons/shield';
	import UserCheckIcon from '@lucide/svelte/icons/user-check';
	import { goto } from '$app/navigation';
	import { Button, cn, DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';

	import { notifications, type Notification } from './center.svelte.ts';

	// The bell: unread count, and the list of notifications in a menu.

	let { size = 'icon' }: { size?: 'icon' | 'icon-sm' } = $props();
	let open = $state(false);

	const ICONS = {
		mention: AtSignIcon,
		assigned: UserCheckIcon,
		invitation: MailIcon,
		suggestion: FileDiffIcon,
		transfer: CrownIcon,
		role: ShieldIcon,
		billing: CreditCardIcon,
		print: PrinterIcon,
		support: LifeBuoyIcon
	} as const;

	async function show(n: Notification) {
		open = false;
		if (!n.read_at) void notifications.markRead([n.id]);
		if (n.url) await goto(n.url);
	}

	const badge = $derived(notifications.unread >= 100 ? '99+' : String(notifications.unread));
</script>

<DropdownMenu bind:open>
	<DropdownMenuTrigger>
		{#snippet child({ props })}
			<Button
				{...props}
				variant="ghost"
				{size}
				class="relative"
				aria-label={notifications.unread > 0
					? `Notifications, ${notifications.unread} unread`
					: 'Notifications'}
				title="Notifications"
				data-testid="notification-bell"
			>
				<BellIcon />
				{#if notifications.unread > 0}
					<span
						class="absolute top-0.5 right-0.5 min-w-4 rounded-full bg-red-600 px-1 text-[10px] leading-4 font-semibold text-white tabular-nums"
						data-testid="notification-count"
					>
						{badge}
					</span>
				{/if}
			</Button>
		{/snippet}
	</DropdownMenuTrigger>
	<DropdownMenuContent
		align="end"
		class="flex max-h-[min(32rem,80dvh)] w-[min(24rem,calc(100vw-1rem))] flex-col p-0"
	>
		<div class="flex items-center gap-1 border-b py-1.5 pr-1.5 pl-3">
			<h2 class="mr-auto text-sm font-semibold">Notifications</h2>
			{#if notifications.unread > 0}
				<Button
					variant="ghost"
					size="sm"
					class="h-7 px-2 text-xs"
					onclick={() => notifications.markRead()}
				>
					<CheckCheckIcon class="size-3.5" /> Mark all read
				</Button>
			{/if}
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="Notification settings"
				title="Notification settings"
				onclick={() => {
					open = false;
					void goto('/account/notifications');
				}}
			>
				<SettingsIcon />
			</Button>
		</div>
		<ol class="min-h-0 flex-1 overflow-y-auto" data-testid="notification-list">
			{#each notifications.items as n (n.id)}
				{@const Icon = ICONS[n.kind]}
				<li>
					<button
						class={cn(
							'hover:bg-accent flex w-full gap-3 px-3 py-2.5 text-left',
							!n.read_at && 'bg-primary/5'
						)}
						onclick={() => show(n)}
						data-testid="notification"
						data-unread={!n.read_at}
					>
						<span
							class="bg-muted text-muted-foreground mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-full"
						>
							<Icon class="size-3.5" />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[13px] leading-snug">{n.title}</span>
							{#if n.body}
								<span class="text-muted-foreground mt-0.5 line-clamp-2 block text-xs">
									{n.body}
								</span>
							{/if}
							<span class="text-muted-foreground mt-0.5 block text-[11px]">
								{formatRelative(n.created_at)}
							</span>
						</span>
						{#if !n.read_at}
							<span class="bg-primary mt-2 size-2 shrink-0 rounded-full" aria-label="Unread"></span>
						{/if}
					</button>
				</li>
			{:else}
				<li class="text-muted-foreground flex flex-col items-center gap-2 px-6 py-10 text-center">
					<BellIcon class="size-6 opacity-50" />
					<span class="text-sm">You're all caught up.</span>
					<span class="text-xs">Mentions, invitations and changes to your work show up here.</span>
				</li>
			{/each}
			{#if notifications.more}
				<li class="flex justify-center p-2">
					<Button variant="ghost" size="sm" onclick={() => notifications.loadOlder()}>
						Show older
					</Button>
				</li>
			{/if}
		</ol>
	</DropdownMenuContent>
</DropdownMenu>
