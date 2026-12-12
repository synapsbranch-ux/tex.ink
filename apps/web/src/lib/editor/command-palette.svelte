<script lang="ts">
	import type { EditorView } from '@codemirror/view';
	import { searchActions, shortcutLabel } from '@texink/editor';
	import { Dialog, DialogContent, DialogTitle, Input } from '@texink/ui';

	interface Command {
		id: string;
		label: string;
		shortcut?: string;
		run: () => void;
	}

	interface Props {
		open: boolean;
		view: EditorView | null;
		/** Screen-level commands (compile, panels, files) shown with the editing actions. */
		extra: Command[];
	}

	let { open = $bindable(), view, extra }: Props = $props();

	let query = $state('');
	let selected = $state(0);
	const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

	const results = $derived.by(() => {
		const words = query.toLowerCase().split(/\s+/).filter(Boolean);
		const screen = extra.filter((c) => words.every((w) => c.label.toLowerCase().includes(w)));
		const editing: Command[] = view
			? searchActions(query).map((a) => ({
					id: a.id,
					label: a.label,
					shortcut: a.shortcut,
					run: () => {
						if (view) {
							a.run(view);
							view.focus();
						}
					}
				}))
			: [];
		return [...screen, ...editing].slice(0, 50);
	});

	$effect(() => {
		void query;
		selected = 0;
	});

	$effect(() => {
		if (open) query = '';
	});

	function choose(command: Command | undefined) {
		if (!command) return;
		open = false;
		// Let the dialog close and return focus before running.
		setTimeout(command.run, 0);
	}

	function keydown(event: KeyboardEvent) {
		if (event.key === 'ArrowDown') selected = Math.min(results.length - 1, selected + 1);
		else if (event.key === 'ArrowUp') selected = Math.max(0, selected - 1);
		else if (event.key === 'Enter') choose(results[selected]);
		else return;
		event.preventDefault();
	}
</script>

<Dialog bind:open>
	<DialogContent class="top-24 translate-y-0 gap-2 p-2 sm:max-w-lg">
		<DialogTitle class="sr-only">Command palette</DialogTitle>
		<Input
			placeholder="Type a command"
			bind:value={query}
			onkeydown={keydown}
			aria-label="Command"
			aria-controls="palette-results"
		/>
		<ul id="palette-results" class="max-h-80 overflow-auto text-sm" role="listbox">
			{#each results as command, i (command.id)}
				<li role="option" aria-selected={i === selected}>
					<button
						class={[
							'flex w-full items-center rounded px-2 py-1.5 text-left',
							i === selected && 'bg-accent'
						]}
						onmouseenter={() => (selected = i)}
						onclick={() => choose(command)}
					>
						{command.label}
						{#if command.shortcut}
							<kbd class="text-muted-foreground ml-auto text-xs">
								{shortcutLabel(command.shortcut, mac)}
							</kbd>
						{/if}
					</button>
				</li>
			{:else}
				<li class="text-muted-foreground px-2 py-1.5">No matching command.</li>
			{/each}
		</ul>
	</DialogContent>
</Dialog>
