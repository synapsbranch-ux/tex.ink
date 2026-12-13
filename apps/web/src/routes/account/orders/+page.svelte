<script lang="ts">
	import { page } from '$app/state';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import PackageIcon from '@lucide/svelte/icons/package';
	import PrinterIcon from '@lucide/svelte/icons/printer';
	import TruckIcon from '@lucide/svelte/icons/truck';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Card,
		CardContent,
		cn,
		Skeleton
	} from '@texink/ui';

	import PdfThumb from '#lib/editor/pdf-thumb.svelte';
	import { money, STATUS_LABELS, type PrintOrder } from '#lib/print/print.svelte.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';

	// Printed copies: where each order is, tracking, and cancelling.

	let orders = $state.raw<PrintOrder[] | null>(null);
	let error = $state<string | null>(null);
	let canceling = $state<PrintOrder | null>(null);
	let confirmOpen = $state(false);
	const focus = page.url.searchParams.get('order');
	const justPaid = page.url.searchParams.get('paid') === '1';

	const FINAL = new Set(['shipped', 'canceled', 'refunded']);
	const STAGES = [
		{ label: 'Ordered', icon: CheckIcon },
		{ label: 'Paid', icon: CheckIcon },
		{ label: 'Printing', icon: PrinterIcon },
		{ label: 'Shipped', icon: TruckIcon }
	];

	function stage(o: PrintOrder) {
		switch (o.status) {
			case 'pending_payment':
				return 0;
			case 'paid':
			case 'submitted':
			case 'failed':
				return 1;
			case 'in_production':
				return 2;
			case 'shipped':
				return 3;
			default:
				return -1;
		}
	}

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/me/print/orders');
			orders = data ?? [];
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	// Payment and printer news arrive in the background: look again while
	// an order is still on its way (often right after paying).
	$effect(() => {
		void load();
		let ticks = 0;
		const timer = setInterval(() => {
			ticks++;
			const moving = orders?.some((o) => !FINAL.has(o.status));
			const soon = justPaid && ticks <= 15;
			if (document.visibilityState === 'visible' && moving && (soon || ticks % 8 === 0))
				void load();
		}, 2000);
		return () => clearInterval(timer);
	});

	const focused = $derived(orders?.find((o) => o.id === focus) ?? null);

	function options(o: PrintOrder) {
		const opts = o.options as { binding?: string; trim?: string };
		const binding =
			{
				paperback: 'Paperback',
				hardcover: 'Hardcover',
				coil: 'Spiral bound',
				saddle: 'Booklet'
			}[opts.binding ?? ''] ?? opts.binding;
		return `${o.quantity} × ${binding}, ${o.page_count} pages`;
	}

	function addressLine(o: PrintOrder) {
		const a = o.address as { name?: string; city?: string; country_code?: string };
		return [a.name, a.city, a.country_code].filter(Boolean).join(', ');
	}

	const date = (iso: string) =>
		new Date(iso).toLocaleDateString(undefined, {
			day: 'numeric',
			month: 'short',
			year: 'numeric'
		});

	async function cancel() {
		if (!canceling) return;
		const { data } = await session.api.POST('/api/v1/me/print/orders/{order}/cancel', {
			params: { path: { order: canceling.id } }
		});
		if (data) orders = (orders ?? []).map((o) => (o.id === data.id ? data : o));
	}
</script>

<svelte:head><title>Orders · TexInk</title></svelte:head>

<div class="grid gap-4">
	<div>
		<h2 class="text-lg font-semibold">Printed copies</h2>
		<p class="text-muted-foreground text-sm">
			Orders of printed books and documents. Order from a project with the Print button.
		</p>
	</div>

	{#if justPaid && focused}
		<Alert data-testid="order-paid">
			<CheckIcon />
			<AlertDescription>
				{#if focused.status === 'pending_payment'}
					Thank you. The payment is being confirmed…
				{:else}
					Thank you, your payment went through. “{focused.title}” is on its way to the printer.
				{/if}
			</AlertDescription>
		</Alert>
	{/if}
	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{/if}

	{#if !orders}
		<Skeleton class="h-40" />
	{:else if orders.length === 0}
		<Card>
			<CardContent class="flex flex-col items-center gap-2 py-10 text-center">
				<PackageIcon class="text-muted-foreground size-8" />
				<p class="text-sm font-medium">No orders yet</p>
				<p class="text-muted-foreground max-w-sm text-sm">
					Open a project and choose Print to have it printed as a book or a booklet and delivered.
				</p>
			</CardContent>
		</Card>
	{:else}
		<ul class="grid gap-3" aria-label="Orders">
			{#each orders as o (o.id)}
				{@const at = stage(o)}
				{@const ended = at < 0}
				<li>
					<Card
						class={cn(o.id === focus && 'ring-primary/40 ring-2')}
						data-testid="print-order"
						data-status={o.status}
					>
						<CardContent class="grid gap-4 sm:grid-cols-[11rem_1fr]">
							<div class="hidden sm:block">
								{#if o.cover_url}
									<PdfThumb url={o.cover_url} label="Cover of {o.title}" />
								{:else}
									<div class="bg-muted flex h-32 items-center justify-center rounded-md">
										<PackageIcon class="text-muted-foreground size-6" />
									</div>
								{/if}
							</div>
							<div class="grid min-w-0 content-start gap-3">
								<div class="flex flex-wrap items-start justify-between gap-2">
									<div class="min-w-0">
										<h3 class="truncate font-medium">{o.title}</h3>
										<p class="text-muted-foreground text-xs">
											{options(o)} · ordered {date(o.created_at)}
										</p>
									</div>
									<div class="flex items-center gap-2">
										<span class="text-sm font-semibold tabular-nums">
											{money(o.price, o.currency)}
										</span>
										<Badge
											variant={o.status === 'shipped' ? 'default' : ended ? 'outline' : 'secondary'}
											data-testid="order-status"
										>
											{STATUS_LABELS[o.status]}
										</Badge>
									</div>
								</div>

								{#if !ended}
									<ol class="flex items-center gap-1" aria-label="Progress">
										{#each STAGES as s, i (s.label)}
											{#if i > 0}
												<span
													class={cn(
														'h-0.5 flex-1 rounded-full',
														i <= at ? 'bg-primary' : 'bg-border'
													)}
													aria-hidden="true"
												></span>
											{/if}
											<li
												class="flex flex-col items-center gap-1"
												aria-current={i === at ? 'step' : undefined}
											>
												<span
													class={cn(
														'flex size-6 items-center justify-center rounded-full border',
														i <= at
															? 'border-primary bg-primary text-primary-foreground'
															: 'text-muted-foreground'
													)}
												>
													<s.icon class="size-3.5" />
												</span>
												<span
													class={cn(
														'text-[11px]',
														i === at ? 'font-medium' : 'text-muted-foreground'
													)}
												>
													{s.label}
												</span>
											</li>
										{/each}
									</ol>
								{/if}

								{#if o.status_message}
									<p class="text-muted-foreground text-sm" data-testid="order-message">
										{o.status_message}
									</p>
								{/if}

								<div class="text-muted-foreground grid gap-1 text-xs">
									<span>To {addressLine(o)}</span>
									{#if o.arrival_min || o.arrival_max}
										<span>
											Expected {o.arrival_min ? date(o.arrival_min) : ''}{o.arrival_min &&
											o.arrival_max
												? ' – '
												: ''}{o.arrival_max ? date(o.arrival_max) : ''}
										</span>
									{/if}
								</div>

								<div class="flex flex-wrap items-center gap-2">
									{#each o.tracking_urls as url, i (url)}
										<Button
											href={url}
											target="_blank"
											rel="noopener noreferrer"
											size="sm"
											variant="outline"
										>
											<TruckIcon />
											Track {o.carrier ?? 'parcel'}{o.tracking_urls.length > 1 ? ` ${i + 1}` : ''}
											<ExternalLinkIcon class="opacity-60" />
										</Button>
									{/each}
									{#if o.project_id}
										<Button href="/project/{o.project_id}" size="sm" variant="ghost">
											Open project
										</Button>
									{/if}
									{#if o.can_cancel}
										<Button
											size="sm"
											variant="ghost"
											class="text-destructive hover:text-destructive ml-auto"
											onclick={() => {
												canceling = o;
												confirmOpen = true;
											}}
										>
											Cancel order
										</Button>
									{/if}
								</div>
							</div>
						</CardContent>
					</Card>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<ConfirmDialog
	bind:open={confirmOpen}
	title="Cancel this order?"
	description={canceling?.status === 'pending_payment'
		? 'Nothing has been charged. The order is dropped.'
		: 'The printer stops the job and you are refunded in full. Refunds take a few days to show.'}
	confirmLabel="Cancel order"
	destructive
	onConfirm={cancel}
/>
