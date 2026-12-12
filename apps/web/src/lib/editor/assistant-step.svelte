<script lang="ts">
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import type { DynamicToolUIPart } from 'ai';

	import type { ToolOutput } from './assistant.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// One thing the agent did, as a compact row: what it did, +/- line
	// counts for edits, and the change itself when expanded.

	let { part, workspace }: { part: DynamicToolUIPart; workspace: Workspace } = $props();

	let open = $state(false);
	const output = $derived(part.state === 'output-available' ? (part.output as ToolOutput) : null);
	const running = $derived(part.state === 'input-streaming' || part.state === 'input-available');
	const failed = $derived(part.state === 'output-error' || output?.ok === false);
	const detail = $derived(output?.detail ?? null);
	const input = $derived((part.input ?? {}) as Record<string, unknown>);

	const VERBS: Record<string, string> = {
		list_files: 'List files',
		read_file: 'Read',
		search: 'Search',
		edit_file: 'Edit',
		write_file: 'Write',
		compile: 'Compile',
		find_package: 'Find package'
	};

	// While it runs: the verb and its target; once done, the server's summary.
	const label = $derived.by(() => {
		if (output) return output.summary.replace(/ \(\+\d+ −\d+\)$/, '');
		const verb = VERBS[part.toolName] ?? part.toolName;
		const target = input.path ?? input.query ?? '';
		return target ? `${verb} ${String(target)}` : verb;
	});
</script>

<li class="group" data-testid="assistant-step">
	<div class="flex min-h-6 items-center gap-2">
		<span
			class={[
				'size-1.5 shrink-0 rounded-full',
				running && 'animate-pulse bg-amber-500',
				!running && failed && 'bg-red-500',
				!running && !failed && 'bg-emerald-500'
			]}
			aria-hidden="true"
		></span>
		<span class="text-muted-foreground min-w-0 flex-1 truncate text-xs" title={label}>
			{label}{running ? '…' : ''}
		</span>
		{#if detail && (detail.added || detail.removed)}
			<span class="shrink-0 font-mono text-[11px] tabular-nums">
				<span class="text-emerald-600 dark:text-emerald-400">+{detail.added}</span>
				<span class="text-red-600 dark:text-red-400">−{detail.removed}</span>
			</span>
			<button
				class="text-muted-foreground hover:text-foreground -mr-1 grid size-5 shrink-0 place-items-center rounded"
				aria-label={open ? 'Hide the change' : 'Show the change'}
				aria-expanded={open}
				onclick={() => (open = !open)}
			>
				<ChevronRightIcon class={['size-3.5 transition-transform', open && 'rotate-90']} />
			</button>
		{/if}
	</div>
	{#if open && detail?.preview}
		<div class="bg-muted/50 mt-1 mb-1 ml-3.5 overflow-hidden rounded-md border">
			<pre
				class="overflow-x-auto px-2 py-1.5 font-mono text-[11px] leading-4">{#each detail.preview as line, i (i)}<span
						class={[
							'block whitespace-pre',
							line.startsWith('+') && 'text-emerald-700 dark:text-emerald-400',
							line.startsWith('-') && 'text-red-700 dark:text-red-400'
						]}>{line}</span
					>{/each}</pre>
			<div
				class="text-muted-foreground flex items-center justify-between border-t px-2 py-1 text-[11px]"
			>
				<span>{detail.more ? `${detail.more} more lines` : ''}</span>
				{#if detail.path}
					<button
						class="hover:text-foreground underline-offset-2 hover:underline"
						onclick={() => workspace.revealPath(detail.path ?? '', detail.line)}
					>
						Open in editor
					</button>
				{/if}
			</div>
		</div>
	{/if}
</li>
