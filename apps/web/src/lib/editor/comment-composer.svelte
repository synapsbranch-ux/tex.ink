<script lang="ts">
	import { Button, Textarea } from '@texink/ui';
	import { tick, untrack } from 'svelte';

	import { mentionedIn, type ProjectMember } from './comments.svelte.ts';

	// A comment box. Typing @ lists the project's members; picking one
	// inserts @Name and mentions them.

	interface Props {
		members: ProjectMember[];
		label: string;
		submitLabel?: string;
		initial?: string;
		/** Members already mentioned in `initial`. */
		initialMentions?: string[];
		autofocus?: boolean;
		placeholder?: string;
		/** Enter sends and Shift+Enter starts a new line (chat). */
		enterSends?: boolean;
		onsubmit: (body: string, mentions: string[]) => Promise<boolean> | boolean;
		oncancel?: () => void;
	}

	let {
		members,
		label,
		submitLabel = 'Comment',
		initial = '',
		initialMentions = [],
		autofocus = false,
		placeholder = 'Write a comment, @ to mention',
		enterSends = false,
		onsubmit,
		oncancel
	}: Props = $props();

	// Props seed the box once; later changes do not reset what is typed.
	let text = $state(untrack(() => initial));
	let ref = $state<HTMLTextAreaElement | null>(null);
	let picked = $state<ProjectMember[]>(
		untrack(() => members.filter((m) => initialMentions.includes(m.user_id)))
	);
	let query = $state<string | null>(null);
	let highlighted = $state(0);
	let busy = $state(false);

	const matches = $derived(
		query === null
			? []
			: members
					.filter((m) => m.name.toLowerCase().includes((query ?? '').toLowerCase()))
					.slice(0, 6)
	);

	$effect(() => {
		const box = ref;
		// After the tab that holds the box is shown.
		if (autofocus && box) requestAnimationFrame(() => box.focus());
	});

	/** The `@word` right before the caret, if any. */
	function updateQuery() {
		if (!ref) return;
		const before = text.slice(0, ref.selectionStart ?? text.length);
		const m = /(^|\s)@([^\s@]*)$/.exec(before);
		query = m ? (m[2] ?? '') : null;
		highlighted = 0;
	}

	function pick(member: ProjectMember) {
		if (!ref) return;
		const caret = ref.selectionStart ?? text.length;
		const before = text.slice(0, caret).replace(/@([^\s@]*)$/, `@${member.name} `);
		text = before + text.slice(caret);
		if (!picked.some((p) => p.user_id === member.user_id)) picked = [...picked, member];
		query = null;
		const at = before.length;
		// Right after the value updates, so typing goes on after the name.
		void tick().then(() => {
			ref?.focus();
			ref?.setSelectionRange(at, at);
		});
	}

	async function submit() {
		const body = text.trim();
		if (!body || busy) return;
		busy = true;
		try {
			// Text typed while sending stays in the box.
			if ((await onsubmit(body, mentionedIn(body, picked))) && text.trim() === body) {
				text = '';
				picked = [];
			}
		} finally {
			busy = false;
		}
	}

	function keydown(event: KeyboardEvent) {
		if (matches.length > 0) {
			if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
				event.preventDefault();
				const step = event.key === 'ArrowDown' ? 1 : -1;
				highlighted = (highlighted + step + matches.length) % matches.length;
				return;
			}
			if (event.key === 'Enter' || event.key === 'Tab') {
				event.preventDefault();
				const m = matches[highlighted];
				if (m) pick(m);
				return;
			}
		}
		if (event.key === 'Escape') {
			if (query !== null) query = null;
			else oncancel?.();
			event.stopPropagation();
		} else if (
			event.key === 'Enter' &&
			(event.ctrlKey || event.metaKey || (enterSends && !event.shiftKey && !event.isComposing))
		) {
			event.preventDefault();
			void submit();
		}
	}
</script>

<div class="relative">
	<Textarea
		bind:ref
		bind:value={text}
		aria-label={label}
		{placeholder}
		class="min-h-14 text-sm"
		oninput={updateQuery}
		onclick={updateQuery}
		onkeydown={keydown}
	/>
	{#if matches.length > 0}
		<ul
			class="bg-popover text-popover-foreground absolute z-20 mt-1 w-full rounded-md border p-1 text-sm shadow-md"
			role="listbox"
			aria-label="Mention someone"
		>
			{#each matches as m, i (m.user_id)}
				<li role="option" aria-selected={i === highlighted}>
					<button
						class={['w-full rounded px-2 py-1 text-left', i === highlighted && 'bg-accent']}
						onmousedown={(e) => {
							e.preventDefault();
							pick(m);
						}}
					>
						{m.name} <span class="text-muted-foreground text-xs">{m.role}</span>
					</button>
				</li>
			{/each}
		</ul>
	{/if}
	<div class="mt-1 flex justify-end gap-1">
		{#if oncancel}
			<Button size="sm" variant="ghost" onclick={oncancel}>Cancel</Button>
		{/if}
		<Button size="sm" disabled={!text.trim() || busy} onclick={submit}>{submitLabel}</Button>
	</div>
</div>
