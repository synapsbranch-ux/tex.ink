<script lang="ts">
	import '../app.css';

	import MenuIcon from '@lucide/svelte/icons/menu';
	import XIcon from '@lucide/svelte/icons/x';
	import { page } from '$app/state';
	import { Button, cn } from '@texink/ui';

	import { APP_URL, CONTACT_EMAIL, START_URL } from '#lib/site.ts';

	let { children } = $props();
	let menuOpen = $state(false);

	const links = [
		{ href: '/#features', label: 'Features' },
		{ href: '/templates', label: 'Templates' },
		{ href: '/pricing', label: 'Pricing' }
	];
	const current = (href: string) => !href.includes('#') && page.url.pathname.startsWith(href);

	$effect(() => {
		void page.url.pathname;
		menuOpen = false;
	});
</script>

<a
	href="#main"
	class="bg-background sr-only z-50 rounded-md px-3 py-2 focus:not-sr-only focus:fixed focus:top-2 focus:left-2"
>
	Skip to content
</a>
<header class="bg-background/85 sticky top-0 z-40 border-b backdrop-blur">
	<div class="mx-auto flex h-14 max-w-6xl items-center gap-6 px-4 sm:px-6">
		<a href="/" class="flex shrink-0 items-center gap-2 font-semibold">
			<img src="/favicon.svg" alt="" class="size-6" />
			TexInk
		</a>
		<nav class="hidden items-center gap-1 text-sm md:flex" aria-label="Main">
			{#each links as link (link.href)}
				<a
					href={link.href}
					class={cn(
						'hover:text-foreground rounded-md px-3 py-1.5 transition-colors',
						current(link.href) ? 'text-foreground font-medium' : 'text-muted-foreground'
					)}
					aria-current={current(link.href) ? 'page' : undefined}
				>
					{link.label}
				</a>
			{/each}
		</nav>
		<div class="ml-auto flex items-center gap-2">
			<Button variant="ghost" size="sm" href={START_URL} class="hidden sm:inline-flex">
				Sign in
			</Button>
			<Button size="sm" href={START_URL}>Start writing</Button>
			<button
				type="button"
				class="hover:bg-accent -mr-2 grid size-9 place-items-center rounded-md md:hidden"
				aria-label={menuOpen ? 'Close the menu' : 'Open the menu'}
				aria-expanded={menuOpen}
				onclick={() => (menuOpen = !menuOpen)}
			>
				{#if menuOpen}<XIcon class="size-5" />{:else}<MenuIcon class="size-5" />{/if}
			</button>
		</div>
	</div>
	{#if menuOpen}
		<nav class="border-t px-4 py-2 md:hidden" aria-label="Main">
			{#each links as link (link.href)}
				<a href={link.href} class="hover:bg-accent block rounded-md px-2 py-2.5">{link.label}</a>
			{/each}
			<a href={START_URL} class="hover:bg-accent block rounded-md px-2 py-2.5">Sign in</a>
		</nav>
	{/if}
</header>

<main id="main">
	{@render children()}
</main>

<footer class="bg-muted/40 border-t">
	<div
		class="text-muted-foreground mx-auto grid max-w-6xl gap-8 px-4 py-12 text-sm sm:grid-cols-4 sm:px-6"
	>
		<div class="grid content-start gap-2">
			<a href="/" class="text-foreground flex items-center gap-2 font-semibold">
				<img src="/favicon.svg" alt="" class="size-5" /> TexInk
			</a>
			<p>Collaborative LaTeX, with an agent at your side.</p>
		</div>
		<div class="grid content-start gap-2">
			<p class="text-foreground font-medium">Product</p>
			<a href="/#features" class="hover:text-foreground">Features</a>
			<a href="/templates" class="hover:text-foreground">Templates</a>
			<a href="/pricing" class="hover:text-foreground">Pricing</a>
		</div>
		<div class="grid content-start gap-2">
			<p class="text-foreground font-medium">Get started</p>
			<a href={START_URL} class="hover:text-foreground">Sign in</a>
			<a href={APP_URL} class="hover:text-foreground">Open the app</a>
			<a href="mailto:{CONTACT_EMAIL}" class="hover:text-foreground">Contact</a>
		</div>
		<div class="grid content-start gap-2">
			<p class="text-foreground font-medium">Legal</p>
			<a href="/terms" class="hover:text-foreground">Terms of service</a>
			<a href="/privacy" class="hover:text-foreground">Privacy policy</a>
		</div>
	</div>
	<p class="text-muted-foreground mx-auto max-w-6xl px-4 pb-10 text-xs sm:px-6">
		© {new Date().getFullYear()} TexInk
	</p>
</footer>
