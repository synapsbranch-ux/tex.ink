<script lang="ts">
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription } from '@texink/ui';

	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import ProjectTable from '#lib/project-table.svelte';
	import { setQuery } from '#lib/query.ts';
	import SearchBox from '#lib/search-box.svelte';
	import { message, session } from '#lib/session.svelte.ts';

	let q = $state(page.url.searchParams.get('q') ?? '');
	let pageNo = $state(Number(page.url.searchParams.get('page') ?? 1) || 1);
	let result = $state<Schema<'Page_ProjectRow'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/projects', {
				params: { query: { q: q.trim() || undefined, page: pageNo } }
			})
			.then(({ data }) => {
				result = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});
</script>

<PageHeader
	title="Projects"
	description="Every project on the platform, most recently active first."
/>

<div class="mb-3">
	<SearchBox
		bind:value={q}
		label="Search projects"
		placeholder="Project name, owner email or project id"
		onSearch={(v) => {
			q = v;
			pageNo = 1;
			setQuery({ q: v, page: 1 });
		}}
	/>
</div>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

<ProjectTable projects={result?.items ?? []} empty={result ? 'No projects match.' : 'Loading…'} />
{#if result}
	<Pager
		page={pageNo}
		total={result.total}
		onPage={(p) => {
			pageNo = p;
			setQuery({ q, page: p });
		}}
	/>
{/if}
