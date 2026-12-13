<script lang="ts">
	import FileIcon from '@lucide/svelte/icons/file';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import ImageIcon from '@lucide/svelte/icons/image';
	import XIcon from '@lucide/svelte/icons/x';
	import { cn } from '@texink/ui';

	import type { Workspace } from './workspace.svelte.ts';

	// Open files as tabs above the source, like VS Code: click to switch,
	// the cross or a middle click to close, drag to reorder.

	let { workspace }: { workspace: Workspace } = $props();

	const tabs = $derived(
		workspace.tabs
			.map((id) => workspace.files.find((f) => f.id === id))
			.filter((f): f is NonNullable<typeof f> => f != null)
	);
	/** Names that appear twice get their folder, to tell them apart. */
	const twice = $derived(
		new Set(tabs.map((t) => t.name).filter((name, i, all) => all.indexOf(name) !== i))
	);
	const isImage = (name: string) => /\.(png|jpe?g|gif|svg|webp|pdf|eps)$/i.test(name);
	let dragged = $state<string | null>(null);
	let strip = $state<HTMLDivElement | null>(null);

	// Keep the shown tab in view.
	$effect(() => {
		const id = workspace.openId;
		if (!id || !strip) return;
		strip
			.querySelector<HTMLElement>(`[data-tab="${CSS.escape(id)}"]`)
			?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
	});
</script>

{#if tabs.length}
	<div
		bind:this={strip}
		class="bg-muted/40 no-scrollbar flex h-9 shrink-0 items-stretch overflow-x-auto border-b"
		role="tablist"
		aria-label="Open files"
		data-testid="editor-tabs"
	>
		{#each tabs as tab, i (tab.id)}
			{@const active = tab.id === workspace.openId}
			{@const path = workspace.pathOf(tab.id) ?? tab.name}
			{@const folder = path.split('/').slice(0, -1).join('/')}
			<div
				role="tab"
				tabindex={active ? 0 : -1}
				aria-selected={active}
				data-tab={tab.id}
				title={path}
				draggable="true"
				class={cn(
					'group relative flex max-w-56 min-w-0 shrink-0 cursor-pointer items-center gap-1.5 border-r pr-1 pl-3 text-[13px] select-none',
					active
						? 'bg-background text-foreground'
						: 'text-muted-foreground hover:bg-background/60 hover:text-foreground',
					dragged === tab.id && 'opacity-50'
				)}
				onclick={() => workspace.open(tab.id)}
				onkeydown={(e) => {
					if (e.key === 'Enter' || e.key === ' ') workspace.open(tab.id);
					if (e.key === 'Delete') workspace.closeTab(tab.id);
				}}
				onauxclick={(e) => {
					if (e.button === 1) {
						e.preventDefault();
						workspace.closeTab(tab.id);
					}
				}}
				ondragstart={(e) => {
					dragged = tab.id;
					e.dataTransfer?.setData('text/plain', tab.name);
				}}
				ondragend={() => (dragged = null)}
				ondragover={(e) => e.preventDefault()}
				ondrop={(e) => {
					e.preventDefault();
					if (dragged && dragged !== tab.id) workspace.moveTab(dragged, i);
					dragged = null;
				}}
			>
				{#if active}
					<span class="bg-primary absolute inset-x-0 top-0 h-0.5" aria-hidden="true"></span>
				{/if}
				{#if tab.kind === 'doc'}
					<FileTextIcon class="size-3.5 shrink-0 opacity-70" />
				{:else if isImage(tab.name)}
					<ImageIcon class="size-3.5 shrink-0 opacity-70" />
				{:else}
					<FileIcon class="size-3.5 shrink-0 opacity-70" />
				{/if}
				<span class="truncate">{tab.name}</span>
				{#if twice.has(tab.name) && folder}
					<span class="text-muted-foreground truncate text-xs">{folder}</span>
				{/if}
				<button
					class={cn(
						'hover:bg-accent ml-0.5 flex size-5 shrink-0 items-center justify-center rounded',
						active ? 'opacity-70' : 'opacity-0 group-hover:opacity-70 focus-visible:opacity-100'
					)}
					aria-label={`Close ${tab.name}`}
					title="Close"
					tabindex="-1"
					onclick={(e) => {
						e.stopPropagation();
						workspace.closeTab(tab.id);
					}}
				>
					<XIcon class="size-3.5" />
				</button>
			</div>
		{/each}
	</div>
{/if}
