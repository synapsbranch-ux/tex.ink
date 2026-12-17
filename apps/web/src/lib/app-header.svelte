<script lang="ts">
	import { page } from '$app/state';
	import LifeBuoyIcon from '@lucide/svelte/icons/life-buoy';
	import { Button, cn, ThemeToggle } from '@texink/ui';

	import AccountMenu from './account-menu.svelte';
	import NotificationBell from './notifications/notification-bell.svelte';
	import { session } from './session.svelte';
	import { help } from './support/help.svelte.ts';

	const links = [
		{ href: '/projects', label: 'Projects' },
		{ href: '/teams', label: 'Teams' },
		{ href: '/account', label: 'Account' }
	];
</script>

<header class="bg-background/95 sticky top-0 z-40 border-b backdrop-blur">
	<div class="mx-auto flex h-14 max-w-6xl items-center gap-2 px-4 min-[430px]:gap-4 sm:gap-6">
		<a href="/projects" class="flex shrink-0 items-center gap-2 font-semibold">
			<img src="/favicon.svg" alt="" class="size-6" />
			<span class="max-[430px]:sr-only">TexInk</span>
		</a>
		<nav class="flex items-center gap-0.5 text-sm sm:gap-1" aria-label="Main">
			{#each links as link (link.href)}
				<a
					href={link.href}
					class={cn(
						'hover:bg-accent rounded-md px-2 py-1.5 min-[430px]:px-2.5 sm:px-3',
						page.url.pathname.startsWith(link.href)
							? 'text-foreground font-medium'
							: 'text-muted-foreground'
					)}
					aria-current={page.url.pathname.startsWith(link.href) ? 'page' : undefined}
				>
					{link.label}
				</a>
			{/each}
		</nav>
		<div class="ml-auto flex items-center gap-1">
			<span class="contents max-[430px]:hidden"><ThemeToggle /></span>
			{#if !session.viewAs}
				<Button
					variant="ghost"
					size="icon"
					aria-label="Help and support"
					title="Help and support"
					onclick={() => (help.open = true)}
				>
					<LifeBuoyIcon />
				</Button>
			{/if}
			<NotificationBell />
			<AccountMenu theme />
		</div>
	</div>
</header>
