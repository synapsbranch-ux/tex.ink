<script lang="ts">
	import { page } from '$app/state';
	import { cn } from '@texink/ui';

	let { children } = $props();

	const sections = [
		{ href: '/account', label: 'Profile' },
		{ href: '/account/security', label: 'Security' },
		{ href: '/account/preferences', label: 'Preferences' },
		{ href: '/account/plan', label: 'Plan and usage' },
		{ href: '/account/tokens', label: 'Access tokens' },
		{ href: '/account/delete', label: 'Delete account' }
	];
</script>

<div class="mx-auto flex max-w-5xl flex-col gap-8 px-4 py-8 md:flex-row">
	<nav class="flex shrink-0 flex-row flex-wrap gap-1 md:w-48 md:flex-col" aria-label="Account">
		{#each sections as section (section.href)}
			<a
				href={section.href}
				class={cn(
					'hover:bg-accent rounded-md px-3 py-1.5 text-sm',
					page.url.pathname === section.href ? 'bg-accent font-medium' : 'text-muted-foreground'
				)}
				aria-current={page.url.pathname === section.href ? 'page' : undefined}
			>
				{section.label}
			</a>
		{/each}
	</nav>
	<div class="min-w-0 flex-1">{@render children()}</div>
</div>
