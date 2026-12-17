<script lang="ts">
	import { page } from '$app/state';
	import BellIcon from '@lucide/svelte/icons/bell';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import KeyRoundIcon from '@lucide/svelte/icons/key-round';
	import LifeBuoyIcon from '@lucide/svelte/icons/life-buoy';
	import PackageIcon from '@lucide/svelte/icons/package';
	import PlugIcon from '@lucide/svelte/icons/plug';
	import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
	import SlidersHorizontalIcon from '@lucide/svelte/icons/sliders-horizontal';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import UserIcon from '@lucide/svelte/icons/user';
	import { cn } from '@texink/ui';

	import NibIcon from '#lib/icons/nib-icon.svelte';

	let { children } = $props();

	const sections = [
		{ href: '/account', label: 'Profile', icon: UserIcon },
		{ href: '/account/security', label: 'Security', icon: ShieldCheckIcon },
		{ href: '/account/preferences', label: 'Preferences', icon: SlidersHorizontalIcon },
		{ href: '/account/notifications', label: 'Notifications', icon: BellIcon },
		{ href: '/account/plan', label: 'Plan and usage', icon: CreditCardIcon },
		{ href: '/account/orders', label: 'Orders', icon: PackageIcon },
		{ href: '/account/support', label: 'Support', icon: LifeBuoyIcon },
		{ href: '/account/ai', label: 'AI', icon: NibIcon },
		{ href: '/account/tokens', label: 'Access tokens', icon: KeyRoundIcon },
		{ href: '/account/integrations', label: 'Integrations', icon: PlugIcon },
		{ href: '/account/privacy', label: 'Your data', icon: DownloadIcon },
		{ href: '/account/delete', label: 'Delete account', icon: Trash2Icon, danger: true }
	];
</script>

<div class="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-8">
	<h1 class="text-2xl font-semibold tracking-tight">Account</h1>
	<div class="flex flex-col gap-6 md:flex-row md:gap-8">
		<nav
			class="no-scrollbar -mx-4 flex shrink-0 flex-row gap-1 overflow-x-auto px-4 md:mx-0 md:-ml-3 md:w-48 md:flex-col md:overflow-visible md:px-0"
			aria-label="Account"
		>
			{#each sections as section (section.href)}
				{@const current =
					page.url.pathname === section.href ||
					(section.href !== '/account' && page.url.pathname.startsWith(`${section.href}/`))}
				<a
					href={section.href}
					class={cn(
						'hover:bg-accent flex items-center gap-2 rounded-md px-3 py-1.5 text-sm whitespace-nowrap',
						current ? 'bg-accent text-foreground font-medium' : 'text-muted-foreground',
						section.danger && !current && 'hover:text-destructive'
					)}
					aria-current={current ? 'page' : undefined}
				>
					<section.icon class={cn('size-4 shrink-0', !current && 'opacity-80')} />
					{section.label}
				</a>
			{/each}
		</nav>
		<div class="min-w-0 flex-1">{@render children()}</div>
	</div>
</div>
