<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import {
		Button,
		cn,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuGroup,
		DropdownMenuItem,
		DropdownMenuLabel,
		DropdownMenuSeparator,
		DropdownMenuTrigger
	} from '@texink/ui';

	import { aiModels, type ModelSlot } from './models.svelte.ts';
	import ProviderLogo from './provider-logo.svelte';
	import { providerName } from './provider-marks.ts';

	// A model menu for one slot: the default first, then every offered model
	// of the right kind with its maker's logo, a short note and its price.

	let {
		slot,
		kind,
		label,
		compact = false,
		onother
	}: {
		slot: ModelSlot;
		kind: 'text' | 'image';
		/** Accessible name of the button. */
		label: string;
		/** A small button for toolbars (the assistant's prompt box). */
		compact?: boolean;
		/** Offer "Other OpenRouter model…" (own key only). */
		onother?: () => void;
	} = $props();

	const settings = $derived(aiModels.settings);
	const chosen = $derived(settings?.chosen[slot] ?? null);
	const effective = $derived(settings?.effective[slot] ?? '');
	const fallback = $derived(settings?.defaults[slot] ?? '');
	const options = $derived(settings?.options.filter((o) => o.kind === kind) ?? []);
	const shown = $derived(aiModels.option(effective));
	const name = (id: string) => aiModels.option(id)?.label ?? id.split('/').at(-1) ?? id;
	const price = (cost: number) => '$'.repeat(Math.max(1, Math.min(4, cost)));
</script>

<DropdownMenu>
	<DropdownMenuTrigger disabled={!settings || aiModels.saving}>
		{#snippet child({ props })}
			<Button
				{...props}
				variant={compact ? 'ghost' : 'outline'}
				size={compact ? 'sm' : 'default'}
				aria-label={label}
				title={compact ? `${label}: ${name(effective)}` : undefined}
				class={cn(
					'justify-start gap-2 font-normal',
					compact
						? 'text-muted-foreground hover:text-foreground h-6 max-w-40 gap-1 px-1.5 text-[11px]'
						: 'w-full sm:w-80'
				)}
				data-testid="model-picker-{slot}"
			>
				<ProviderLogo
					provider={effective}
					class={compact ? 'size-4 border-0 bg-transparent' : ''}
				/>
				<span
					class={cn('min-w-0 flex-1 truncate text-left', compact && 'hidden @[22rem]:inline')}
					data-testid="model-picker-{slot}-value"
				>
					{shown?.label ?? name(effective)}
				</span>
				{#if !compact && !chosen}
					<span class="text-muted-foreground text-xs">Default</span>
				{/if}
				<ChevronDownIcon class={compact ? 'size-3' : 'opacity-60'} />
			</Button>
		{/snippet}
	</DropdownMenuTrigger>
	<DropdownMenuContent align="start" class="max-h-96 w-80 overflow-y-auto">
		<DropdownMenuItem onSelect={() => aiModels.choose(slot, null)} class="gap-2">
			<ProviderLogo provider={fallback} />
			<span class="min-w-0 flex-1">
				<span class="block truncate">Default · {name(fallback)}</span>
				<span class="text-muted-foreground block text-xs">Chosen by TexInk for this job</span>
			</span>
			{#if !chosen}<CheckIcon class="size-4" />{/if}
		</DropdownMenuItem>
		<DropdownMenuSeparator />
		<DropdownMenuGroup>
			<DropdownMenuLabel class="text-muted-foreground text-xs font-normal">
				{kind === 'image' ? 'Image models' : 'Text models'}
			</DropdownMenuLabel>
			{#each options as option (option.id)}
				<DropdownMenuItem
					onSelect={() => aiModels.choose(slot, option.id)}
					class="gap-2"
					data-testid="model-option"
				>
					<ProviderLogo provider={option.provider} />
					<span class="min-w-0 flex-1">
						<span class="flex items-baseline gap-1.5">
							<span class="truncate">{option.label}</span>
							<span class="text-muted-foreground text-[11px]">{providerName(option.provider)}</span>
						</span>
						{#if option.note}
							<span class="text-muted-foreground block truncate text-xs">{option.note}</span>
						{/if}
					</span>
					<span
						class="text-muted-foreground font-mono text-[11px] tabular-nums"
						title="Relative price"
						aria-label="Price {option.cost} of 4"
					>
						{price(option.cost)}
					</span>
					{#if chosen === option.id}<CheckIcon class="size-4" />{/if}
				</DropdownMenuItem>
			{/each}
		</DropdownMenuGroup>
		{#if onother}
			<DropdownMenuSeparator />
			<DropdownMenuItem onSelect={onother}>Other OpenRouter model…</DropdownMenuItem>
		{/if}
	</DropdownMenuContent>
</DropdownMenu>
