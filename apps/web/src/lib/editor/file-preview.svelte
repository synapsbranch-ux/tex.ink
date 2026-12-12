<script lang="ts">
	import { Button } from '@texink/ui';

	import { formatBytes } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	import type { FileEntry } from './tree.ts';

	let { projectId, entry }: { projectId: string; entry: FileEntry } = $props();

	let content = $state<{ url: string; content_type: string } | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		const id = entry.id;
		content = null;
		error = null;
		session.api
			.GET('/api/v1/projects/{id}/files/{entry}/content', {
				params: { path: { id: projectId, entry: id } }
			})
			.then(({ data }) => {
				if (data && data.kind === 'file') content = data;
			})
			.catch((e) => (error = message(e)));
	});
</script>

<div class="flex h-full flex-col items-center justify-center gap-4 overflow-auto p-6 text-sm">
	{#if error}
		<p class="text-destructive">{error}</p>
	{:else if content}
		{#if content.content_type.startsWith('image/')}
			<img
				src={content.url}
				alt={entry.name}
				class="max-h-[70vh] max-w-full rounded border bg-white"
			/>
		{:else}
			<p class="text-muted-foreground">This file cannot be shown here.</p>
		{/if}
		<p class="text-muted-foreground">{entry.name} · {formatBytes(entry.size)}</p>
		<Button variant="outline" href={content.url} download={entry.name}>Download</Button>
	{:else}
		<p class="text-muted-foreground">Loading…</p>
	{/if}
</div>
