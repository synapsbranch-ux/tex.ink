<script lang="ts">
	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import UserIcon from '@lucide/svelte/icons/user';
	import { page } from '$app/state';
	import {
		Button,
		cn,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuLabel,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
		ThemeToggle
	} from '@texink/ui';

	import { session } from './session.svelte';

	const links = [
		{ href: '/projects', label: 'Projects' },
		{ href: '/account', label: 'Account' }
	];

	const initials = $derived(
		(session.me?.display_name ?? '?')
			.split(/\s+/)
			.map((part) => part[0] ?? '')
			.join('')
			.slice(0, 2)
			.toUpperCase()
	);
</script>

<header class="bg-background/95 sticky top-0 z-40 border-b backdrop-blur">
	<div class="mx-auto flex h-14 max-w-6xl items-center gap-6 px-4">
		<a href="/projects" class="flex items-center gap-2 font-semibold">
			<img src="/favicon.svg" alt="" class="size-6" />
			TexInk
		</a>
		<nav class="flex items-center gap-1 text-sm" aria-label="Main">
			{#each links as link (link.href)}
				<a
					href={link.href}
					class={cn(
						'hover:bg-accent rounded-md px-3 py-1.5',
						page.url.pathname.startsWith(link.href) ? 'text-foreground' : 'text-muted-foreground'
					)}
					aria-current={page.url.pathname.startsWith(link.href) ? 'page' : undefined}
				>
					{link.label}
				</a>
			{/each}
		</nav>
		<div class="ml-auto flex items-center gap-2">
			<ThemeToggle />
			<DropdownMenu>
				<DropdownMenuTrigger>
					{#snippet child({ props })}
						<Button {...props} variant="ghost" size="icon" aria-label="Account menu">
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
					<DropdownMenuItem onSelect={() => session.signOut()}>
						<LogOutIcon /> Sign out
					</DropdownMenuItem>
				</DropdownMenuContent>
			</DropdownMenu>
		</div>
	</div>
</header>
