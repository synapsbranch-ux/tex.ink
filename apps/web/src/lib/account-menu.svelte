<script lang="ts">
	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import MoonIcon from '@lucide/svelte/icons/moon';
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

	import { session } from './session.svelte';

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
		{#if theme}
			<DropdownMenuItem onSelect={toggleMode}>
				{#if mode.current === 'dark'}<SunIcon /> Light theme{:else}<MoonIcon /> Dark theme{/if}
			</DropdownMenuItem>
		{/if}
		<DropdownMenuItem onSelect={() => session.signOut()}>
			<LogOutIcon /> Sign out
		</DropdownMenuItem>
	</DropdownMenuContent>
</DropdownMenu>
