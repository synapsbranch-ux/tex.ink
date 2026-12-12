<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Dialog,
		DialogContent,
		DialogDescription,
		DialogHeader,
		DialogTitle,
		Label
	} from '@texink/ui';

	import { message, session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	import type { Workspace } from './workspace.svelte.ts';

	let { open = $bindable(), workspace }: { open: boolean; workspace: Workspace } = $props();

	let saved = $state<string | null>(null);
	const owner = $derived(workspace.role === 'owner');
	const docs = $derived([...workspace.paths].filter(([, e]) => e.kind === 'doc'));

	async function update(body: Schema<'UpdateProject'>) {
		saved = null;
		try {
			const { data } = await session.api.PATCH('/api/v1/projects/{id}', {
				params: { path: { id: workspace.id } },
				body
			});
			if (data) workspace.project = data;
			saved = 'Settings saved.';
		} catch (e) {
			saved = message(e);
		}
	}
</script>

<Dialog bind:open>
	<DialogContent class="sm:max-w-md">
		<DialogHeader>
			<DialogTitle>Project settings</DialogTitle>
			{#if !owner}<DialogDescription>Only the owner can change these.</DialogDescription>{/if}
		</DialogHeader>
		{#if workspace.project}
			{@const project = workspace.project}
			<div class="grid gap-4">
				<div class="grid gap-2">
					<Label for="main-document">Main document</Label>
					<Select
						id="main-document"
						disabled={!owner}
						value={project.main_document_id ?? ''}
						onchange={(e) => update({ main_document_id: e.currentTarget.value || null })}
					>
						<option value="" disabled>Choose a document</option>
						{#each docs as [path, entry] (entry.id)}
							<option value={entry.id}>{path}</option>
						{/each}
					</Select>
				</div>
				<div class="grid gap-2">
					<Label for="compiler">Compiler</Label>
					<Select
						id="compiler"
						disabled={!owner}
						value={project.compiler}
						onchange={(e) => update({ compiler: e.currentTarget.value as Schema<'CompilerName'> })}
					>
						<option value="pdflatex">pdfLaTeX</option>
						<option value="xelatex">XeLaTeX</option>
						<option value="lualatex">LuaLaTeX</option>
						<option value="latex">LaTeX</option>
					</Select>
				</div>
				<div class="grid gap-2">
					<Label for="spellcheck">Spellcheck language</Label>
					<Select
						id="spellcheck"
						disabled={!owner}
						value={project.spellcheck_language}
						onchange={(e) => update({ spellcheck_language: e.currentTarget.value })}
					>
						<option value="en">English</option>
						<option value="fr">French</option>
					</Select>
				</div>
				{#if saved}<p class="text-muted-foreground text-sm" role="status">{saved}</p>{/if}
			</div>
		{/if}
	</DialogContent>
</Dialog>
