<script lang="ts">
	import '../app.css';

	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import MenuIcon from '@lucide/svelte/icons/menu';
	import PanelLeftIcon from '@lucide/svelte/icons/panel-left';
	import ShieldAlertIcon from '@lucide/svelte/icons/shield-alert';
	import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
	import SquareArrowOutUpRightIcon from '@lucide/svelte/icons/square-arrow-out-up-right';
	import XIcon from '@lucide/svelte/icons/x';
	import { afterNavigate } from '$app/navigation';
	import { asset, resolve } from '$app/paths';
	import { page } from '$app/state';
	import {
		Alert,
		AlertDescription,
		AlertTitle,
		Button,
		cn,
		ModeWatcher,
		Spinner,
		ThemeToggle,
		Tooltip,
		TooltipContent,
		TooltipProvider,
		TooltipTrigger
	} from '@texink/ui';
	import { onMount } from 'svelte';

	import { NAV } from '#lib/nav.ts';
	import { session } from '#lib/session.svelte.ts';

	let { children } = $props();

	const COLLAPSED_KEY = 'texink-admin-nav-collapsed';
	let collapsed = $state(false);
	let drawer = $state(false);

	const isCallback = $derived(page.url.pathname.startsWith(resolve('/auth/callback')));

	onMount(() => {
		collapsed = localStorage.getItem(COLLAPSED_KEY) === '1';
		void session.start();
	});

	/** Conversations waiting on us, shown beside Support. */
	let waiting = $state(0);
	async function loadWaiting() {
		if (session.status !== 'signed-in') return;
		try {
			const { data } = await session.api.GET('/api/v1/admin/support/counts');
			waiting = data?.open ?? 0;
		} catch {
			// The badge is a hint; the inbox shows the real state.
		}
	}
	$effect(() => {
		if (session.status !== 'signed-in') return;
		void loadWaiting();
		const timer = setInterval(() => void loadWaiting(), 60_000);
		return () => clearInterval(timer);
	});

	afterNavigate(() => {
		drawer = false;
		void loadWaiting();
	});

	function toggle() {
		collapsed = !collapsed;
		localStorage.setItem(COLLAPSED_KEY, collapsed ? '1' : '0');
	}

	function matches(href: string): boolean {
		const path = page.url.pathname.replace(/\/$/, '');
		const target = resolve(href as '/').replace(/\/$/, '');
		return href === '/' ? path === target : path === target || path.startsWith(`${target}/`);
	}

	/** The most specific section holding the page: Payments, not Finance,
	 * on /finance/payments. */
	function active(href: string): boolean {
		if (!matches(href)) return false;
		return !NAV.some((s) =>
			s.items.some((i) => i.href.length > href.length && i.href.startsWith(href) && matches(i.href))
		);
	}
</script>

<ModeWatcher />
<TooltipProvider>
	{#if isCallback}
		{@render children()}
	{:else if session.status === 'loading'}
		<div class="flex min-h-dvh items-center justify-center" aria-busy="true">
			<Spinner class="size-6" />
		</div>
	{:else if session.status !== 'signed-in'}
		<main class="flex min-h-dvh items-center justify-center px-4">
			<div class="w-full max-w-sm text-center">
				<div
					class="bg-primary/10 text-primary mx-auto mb-4 flex size-11 items-center justify-center rounded-full"
				>
					{#if session.status === 'signed-out'}
						<ShieldCheckIcon class="size-5" aria-hidden="true" />
					{:else}
						<ShieldAlertIcon class="size-5" aria-hidden="true" />
					{/if}
				</div>
				<h1 class="text-xl font-semibold">TexInk admin</h1>
				{#if session.status === 'signed-out'}
					<p class="text-muted-foreground mt-2 text-sm">
						For platform operators. You need the admin role and a sign-in with a second factor.
					</p>
					<Button class="mt-6 w-full" onclick={() => session.signIn()}>Sign in</Button>
				{:else if session.status === 'needs-mfa'}
					<p class="text-muted-foreground mt-2 text-sm">
						Your account has the admin role, but this session was signed in without a second factor.
						Sign in again and confirm with your authenticator app or security key.
					</p>
					<Button class="mt-6 w-full" onclick={() => session.signIn(undefined, true)}>
						Sign in with a second factor
					</Button>
				{:else if session.status === 'forbidden'}
					<p class="text-muted-foreground mt-2 text-sm">
						{session.me?.email} does not have access to the admin console.
					</p>
					<div class="mt-6 flex flex-col gap-2">
						<Button href="/projects" variant="outline">Back to TexInk</Button>
						<Button variant="ghost" onclick={() => session.signOut()}>Sign out</Button>
					</div>
				{:else}
					<Alert variant="destructive" class="mt-4 text-left">
						<AlertTitle>The console could not start</AlertTitle>
						<AlertDescription>{session.error}</AlertDescription>
					</Alert>
					<Button class="mt-4" variant="outline" onclick={() => window.location.reload()}>
						Try again
					</Button>
				{/if}
			</div>
		</main>
	{:else}
		{#snippet navigation(compact: boolean)}
			<nav aria-label="Admin sections" class="flex flex-col gap-4">
				{#each NAV as section (section.group)}
					<div>
						{#if !compact}
							<div class="text-muted-foreground mb-1 px-2 text-[11px] font-medium uppercase">
								{section.group}
							</div>
						{/if}
						<ul class="flex flex-col gap-0.5">
							{#each section.items as item (item.href)}
								{@const on = active(item.href)}
								<li>
									{#if compact}
										<Tooltip>
											<TooltipTrigger>
												{#snippet child({ props })}
													<a
														{...props}
														href={resolve(item.href)}
														aria-label={item.label}
														aria-current={on ? 'page' : undefined}
														class={cn(
															'hover:bg-sidebar-accent flex size-9 items-center justify-center rounded-md',
															on && 'bg-sidebar-accent text-foreground'
														)}
													>
														<item.icon class="size-4" aria-hidden="true" />
													</a>
												{/snippet}
											</TooltipTrigger>
											<TooltipContent side="right">{item.label}</TooltipContent>
										</Tooltip>
									{:else}
										<a
											href={resolve(item.href)}
											aria-current={on ? 'page' : undefined}
											class={cn(
												'text-muted-foreground hover:bg-sidebar-accent hover:text-foreground flex h-8 items-center gap-2.5 rounded-md px-2 text-sm',
												on && 'bg-sidebar-accent text-foreground font-medium'
											)}
										>
											<item.icon class="size-4 shrink-0" aria-hidden="true" />
											{item.label}
											{#if item.href === '/support' && waiting > 0}
												<span
													class="bg-primary text-primary-foreground ml-auto rounded-full px-1.5 text-[11px] leading-5 font-medium tabular-nums"
													aria-label="{waiting} waiting"
												>
													{waiting}
												</span>
											{/if}
										</a>
									{/if}
								</li>
							{/each}
						</ul>
					</div>
				{/each}
			</nav>
		{/snippet}

		<div class="flex min-h-dvh">
			<!-- Sidebar: full or an icon rail on wide screens. -->
			<aside
				class={cn(
					'bg-sidebar sticky top-0 hidden h-dvh shrink-0 flex-col border-r transition-[width] duration-200 lg:flex',
					collapsed ? 'w-14 items-center' : 'w-56'
				)}
			>
				<div
					class={cn(
						'flex h-14 items-center border-b',
						collapsed ? 'justify-center' : 'justify-between px-3'
					)}
				>
					{#if !collapsed}
						<a href={resolve('/')} class="flex items-center gap-2 font-semibold">
							<img src={asset('favicon.svg')} alt="" class="size-5" />
							TexInk <span class="text-muted-foreground font-normal">admin</span>
						</a>
					{/if}
					<Button
						variant="ghost"
						size="icon-sm"
						aria-label={collapsed ? 'Expand the sidebar' : 'Collapse the sidebar'}
						aria-expanded={!collapsed}
						onclick={toggle}
					>
						<PanelLeftIcon />
					</Button>
				</div>
				<div class={cn('flex-1 overflow-y-auto py-3', collapsed ? 'px-2.5' : 'px-2')}>
					{@render navigation(collapsed)}
				</div>
			</aside>

			<!-- Drawer on phones and tablets. -->
			{#if drawer}
				<div class="fixed inset-0 z-40 lg:hidden">
					<button
						class="absolute inset-0 bg-black/40"
						aria-label="Close the menu"
						onclick={() => (drawer = false)}
					></button>
					<aside class="bg-sidebar absolute inset-y-0 left-0 flex w-64 flex-col border-r shadow-lg">
						<div class="flex h-14 items-center justify-between border-b px-3">
							<span class="flex items-center gap-2 font-semibold">
								<img src={asset('favicon.svg')} alt="" class="size-5" />
								TexInk <span class="text-muted-foreground font-normal">admin</span>
							</span>
							<Button
								variant="ghost"
								size="icon-sm"
								aria-label="Close the menu"
								onclick={() => (drawer = false)}
							>
								<XIcon />
							</Button>
						</div>
						<div class="flex-1 overflow-y-auto p-2">{@render navigation(false)}</div>
					</aside>
				</div>
			{/if}

			<div class="flex min-w-0 flex-1 flex-col">
				<header
					class="bg-background/95 sticky top-0 z-30 flex h-14 items-center gap-2 border-b px-3 backdrop-blur sm:px-5"
				>
					<Button
						variant="ghost"
						size="icon-sm"
						class="lg:hidden"
						aria-label="Open the menu"
						onclick={() => (drawer = true)}
					>
						<MenuIcon />
					</Button>
					<span class="font-semibold lg:hidden">Admin</span>
					<div class="ml-auto flex items-center gap-1">
						<span class="text-muted-foreground mr-2 hidden truncate text-sm sm:inline">
							{session.me?.email}
						</span>
						<Button variant="ghost" size="sm" href="/projects" class="hidden sm:inline-flex">
							<SquareArrowOutUpRightIcon />Open TexInk
						</Button>
						<ThemeToggle />
						<Button
							variant="ghost"
							size="icon-sm"
							aria-label="Sign out"
							onclick={() => session.signOut()}
						>
							<LogOutIcon />
						</Button>
					</div>
				</header>
				<main class="mx-auto w-full max-w-7xl flex-1 px-3 py-5 sm:px-5 sm:py-6">
					{@render children()}
				</main>
			</div>
		</div>
	{/if}
</TooltipProvider>
