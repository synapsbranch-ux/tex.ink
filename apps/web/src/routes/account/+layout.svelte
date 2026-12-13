<script lang="ts">
	import { page } from '$app/state';
	import { cn } from '@texink/ui';

	let { children } = $props();

	const sections = [
		{ href: '/account', label: 'Profile' },
		{ href: '/account/security', label: 'Security' },
		{ href: '/account/preferences', label: 'Preferences' },
		{ href: '/account/plan', label: 'Plan and usage' },
		{ href: '/account/ai', label: 'AI' },
		{ href: '/account/tokens', label: 'Access tokens' },
		{ href: '/account/integrations', label: 'Integrations' },
		{ href: '/account/delete', label: 'Delete account' }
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
				<a
					href={section.href}
					class={cn(
						'hover:bg-accent rounded-md px-3 py-1.5 text-sm whitespace-nowrap',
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
</div>
