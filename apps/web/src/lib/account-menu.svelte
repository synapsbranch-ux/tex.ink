<script lang="ts">
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import LifeBuoyIcon from '@lucide/svelte/icons/life-buoy';
	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import SlidersHorizontalIcon from '@lucide/svelte/icons/sliders-horizontal';
	import MoonIcon from '@lucide/svelte/icons/moon';
	import PackageIcon from '@lucide/svelte/icons/package';
	import SunIcon from '@lucide/svelte/icons/sun';
	import UserIcon from '@lucide/svelte/icons/user';
	import {
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuLabel,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
		mode,
		toggleMode
	} from '@texink/ui';

	import NibIcon from './icons/nib-icon.svelte';
	import { session } from './session.svelte';
	import { help } from './support/help.svelte.ts';

	// The avatar menu: who is signed in, account, theme and sign out.

	let { theme = false, size = 'icon' }: { theme?: boolean; size?: 'icon' | 'icon-sm' } = $props();

	const initials = $derived(
		(session.me?.display_name ?? '?')
			.split(/\s+/)
			.map((part) => part[0] ?? '')
			.join('')
			.slice(0, 2)
			.toUpperCase()
	);
</script>

<DropdownMenu>
	<DropdownMenuTrigger>
		{#snippet child({ props })}
			<Button {...props} variant="ghost" {size} class="rounded-full" aria-label="Account menu">
				{#if session.me?.avatar_url}
					<img src={session.me.avatar_url} alt="" class="size-7 rounded-full" />
				{:else}
					<span
						class="bg-muted flex size-7 items-center justify-center rounded-full text-xs font-medium"
					>
						{initials}
					</span>
				{/if}
			</Button>
		{/snippet}
	</DropdownMenuTrigger>
	<DropdownMenuContent align="end" class="w-56">
		<DropdownMenuLabel>
			<div class="truncate">{session.me?.display_name}</div>
			<div class="text-muted-foreground truncate text-xs font-normal">
				{session.me?.email}
			</div>
		</DropdownMenuLabel>
		<DropdownMenuSeparator />
		<DropdownMenuItem onSelect={() => (window.location.href = '/account')}>
			<UserIcon /> Account
		</DropdownMenuItem>
		<DropdownMenuItem onSelect={() => (window.location.href = '/account/preferences')}>
			<SlidersHorizontalIcon /> Preferences
		</DropdownMenuItem>
		<DropdownMenuItem onSelect={() => (window.location.href = '/account/ai')}>
			<NibIcon /> AI models and key
		</DropdownMenuItem>
		<DropdownMenuItem onSelect={() => (window.location.href = '/account/plan')}>
			<CreditCardIcon /> Plan and usage
		</DropdownMenuItem>
		<DropdownMenuItem onSelect={() => (window.location.href = '/account/orders')}>
			<PackageIcon /> Print orders
		</DropdownMenuItem>
		{#if !session.viewAs}
			<DropdownMenuItem onSelect={() => (help.open = true)}>
				<LifeBuoyIcon /> Help and support
			</DropdownMenuItem>
		{/if}
		<DropdownMenuSeparator />
		{#if theme}
			<DropdownMenuItem onSelect={toggleMode}>
				{#if mode.current === 'dark'}<SunIcon /> Light theme{:else}<MoonIcon /> Dark theme{/if}
			</DropdownMenuItem>
		{/if}
		<DropdownMenuItem onSelect={() => session.signOut()}>
			<LogOutIcon />
			{session.viewAs ? 'Exit the view' : 'Sign out'}
		</DropdownMenuItem>
	</DropdownMenuContent>
</DropdownMenu>
