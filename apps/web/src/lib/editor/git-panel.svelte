<script lang="ts">
	import ArrowDownToLineIcon from '@lucide/svelte/icons/arrow-down-to-line';
	import ArrowUpFromLineIcon from '@lucide/svelte/icons/arrow-up-from-line';
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-exclamation-point';
	import {
		Button,
		cn,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
		Spinner,
		Textarea
	} from '@texink/ui';

	import GithubMark from '#lib/icons/github-mark.svelte';
	import Select from '#lib/ui/select.svelte';
	import { formatRelative } from '#lib/format.ts';

	import type { GitChange, Repository } from './git.svelte.ts';
	import PanelHeader from './panel-header.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	// The GitHub side panel: connect, link a repository branch, then the
	// changes view with pull and push. Conflicts are settled file by file.

	let {
		workspace,
		onhide,
		compact = false
	}: { workspace: Workspace; onhide?: () => void; compact?: boolean } = $props();
	const git = $derived(workspace.git);

	let repoId = $state('');
	let branch = $state('');
	let message = $state('');

	$effect(() => {
		void git.load();
	});

	const repo = $derived<Repository | undefined>(
		git.repositories?.find((r) => String(r.id) === repoId)
	);

	async function pickRepo() {
		branch = '';
		if (!repo) return;
		await git.loadBranches(repo);
		branch =
			repo.default_branch && git.branches.includes(repo.default_branch)
				? repo.default_branch
				: (git.branches[0] ?? '');
	}

	const changes = $derived(git.status?.changes ?? []);
	const conflicts = $derived(changes.filter((c) => c.direction === 'conflict'));
	const incoming = $derived(changes.filter((c) => c.direction === 'pull'));
	const outgoing = $derived(changes.filter((c) => c.direction === 'push'));

	const LETTER = { added: 'A', modified: 'M', deleted: 'D' } as const;
	const WORD = { added: 'added', modified: 'changed', deleted: 'deleted' } as const;

	function side(c: GitChange) {
		const k = c.direction === 'push' ? c.local : c.remote;
		return k ?? 'modified';
	}

	async function push(e: SubmitEvent) {
		e.preventDefault();
		if (!message.trim()) return;
		if (await git.push(message.trim())) message = '';
	}
</script>

{#snippet changeRow(c: GitChange)}
	{@const kind = side(c)}
	<li>
		<button
			class={cn(
				'hover:bg-accent flex w-full items-center gap-2 rounded-md px-2 py-1 text-left',
				git.open === c.path && 'bg-accent'
			)}
			aria-expanded={git.open === c.path}
			onclick={() => git.openDiff(c.path)}
			data-testid="git-change"
		>
			<span
				class={cn(
					'w-3 shrink-0 text-center font-mono text-[11px] font-semibold',
					kind === 'added' && 'text-emerald-600 dark:text-emerald-400',
					kind === 'deleted' && 'text-red-600 dark:text-red-400',
					kind === 'modified' && 'text-amber-600 dark:text-amber-400'
				)}
				title={WORD[kind]}
			>
				{LETTER[kind]}
			</span>
			<span class="min-w-0 flex-1 truncate" title={c.path}>{c.path}</span>
		</button>
		{#if c.direction === 'conflict'}
			<div
				class="bg-muted mx-2 mt-1 mb-1.5 grid grid-cols-2 gap-0.5 rounded-md p-0.5 text-xs font-medium"
				role="radiogroup"
				aria-label={`Version of ${c.path} to keep`}
			>
				{#each [['mine', 'Keep mine'], ['theirs', 'Take GitHub’s']] as const as [value, text] (value)}
					<button
						role="radio"
						aria-checked={git.resolutions[c.path] === value}
						class={cn(
							'h-6 rounded-[5px] transition-colors',
							git.resolutions[c.path] === value
								? 'bg-background text-foreground shadow-xs'
								: 'text-muted-foreground hover:text-foreground'
						)}
						onclick={() => git.resolve(c.path, value)}
					>
						{text}
					</button>
				{/each}
			</div>
		{/if}
		{#if git.open === c.path}
			<div class="mx-2 mb-2 overflow-hidden rounded-md border" data-testid="git-diff">
				<p class="text-muted-foreground border-b px-2 py-1 text-[11px]">
					<span class="text-red-600 dark:text-red-400">−</span> in TexInk ·
					<span class="text-emerald-600 dark:text-emerald-400">+</span> on GitHub
				</p>
				{#if !git.diff}
					<div class="flex justify-center p-3"><Spinner class="size-4" /></div>
				{:else if !git.diff.text}
					<p class="text-muted-foreground p-2 text-xs">A binary file: no line-by-line view.</p>
				{:else if git.diff.too_large}
					<p class="text-muted-foreground p-2 text-xs">Too large to compare here.</p>
				{:else if git.diff.hunks.length === 0}
					<p class="text-muted-foreground p-2 text-xs">The same on both sides.</p>
				{:else}
					<div class="max-h-72 overflow-auto font-mono text-[11px] leading-[18px]">
						{#each git.diff.hunks as hunk, i (i)}
							{#if i > 0}<div class="bg-muted/60 text-muted-foreground text-center">⋯</div>{/if}
							{#each hunk.lines as line, j (j)}
								<div
									class={cn(
										'px-2 whitespace-pre',
										line.op === '+' && 'bg-emerald-500/10',
										line.op === '-' && 'bg-red-500/10'
									)}
								>
									<span class="text-muted-foreground inline-block w-3 select-none">
										{line.op === ' ' ? '' : line.op === '-' ? '−' : '+'}
									</span>{line.text}
								</div>
							{/each}
						{/each}
					</div>
				{/if}
			</div>
		{/if}
	</li>
{/snippet}

{#snippet section(title: string, list: GitChange[], testid: string)}
	{#if list.length}
		<section class="px-1 pb-2" data-testid={testid}>
			<h3
				class="text-muted-foreground flex items-center justify-between px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide uppercase"
			>
				{title}
				<span class="tabular-nums">{list.length}</span>
			</h3>
			<ul>
				{#each list as c (c.path)}{@render changeRow(c)}{/each}
			</ul>
		</section>
	{/if}
{/snippet}

<div class="flex h-full min-h-0 flex-col text-sm" data-testid="git-panel">
	<PanelHeader title="GitHub" {onhide} {compact}>
		{#if git.linked && git.ready}
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="Check GitHub for changes"
				title="Check GitHub for changes"
				disabled={git.busy !== null}
				onclick={() => git.refresh()}
			>
				<RefreshCwIcon class={cn(git.busy === 'status' && 'animate-spin')} />
			</Button>
		{/if}
		{#if git.linked}
			<DropdownMenu>
				<DropdownMenuTrigger>
					{#snippet child({ props })}
						<Button {...props} variant="ghost" size="icon-sm" aria-label="GitHub actions">
							<EllipsisIcon />
						</Button>
					{/snippet}
				</DropdownMenuTrigger>
				<DropdownMenuContent align="end" class="w-56">
					<DropdownMenuItem
						onSelect={() => window.open(git.linked?.html_url, '_blank', 'noopener')}
					>
						<ExternalLinkIcon /> Open on GitHub
					</DropdownMenuItem>
					{#if git.info?.can_sync}
						<DropdownMenuSeparator />
						<DropdownMenuItem onSelect={() => git.unlink()}>
							<GitBranchIcon /> Unlink repository
						</DropdownMenuItem>
					{/if}
				</DropdownMenuContent>
			</DropdownMenu>
		{/if}
	</PanelHeader>

	<div class="min-h-0 flex-1 overflow-y-auto">
		{#if !git.info}
			<div class="flex justify-center p-6"><Spinner class="size-5" /></div>
		{:else if !git.info.available}
			<p class="text-muted-foreground p-4">GitHub sync is not set up on this server.</p>
		{:else if !git.info.in_plan}
			<div class="flex flex-col gap-3 p-4">
				<p class="text-muted-foreground">
					Syncing with GitHub comes with paid plans. Link a repository to push your writing as
					commits and pull changes made elsewhere.
				</p>
				<Button href="/account/plan" variant="outline" size="sm" class="self-start">
					See plans
				</Button>
			</div>
		{:else if !git.info.can_sync}
			{#if git.linked}
				<p class="text-muted-foreground p-4">
					Linked to
					<a
						class="text-foreground underline"
						href={git.linked.html_url}
						target="_blank"
						rel="noopener"
					>
						{git.linked.owner}/{git.linked.repo}
					</a>
					on <span class="font-mono text-xs">{git.linked.branch}</span>. Editors pull and push.
				</p>
			{:else}
				<p class="text-muted-foreground p-4">This project is not linked to GitHub.</p>
			{/if}
		{:else if !git.info.connected || git.reconnect}
			<div class="flex flex-col gap-3 p-4">
				<p class="text-muted-foreground">
					{git.reconnect
						? 'GitHub asks you to connect again.'
						: 'Connect your GitHub account to link this project to a repository. Your commits will carry your name.'}
				</p>
				<Button
					size="sm"
					class="self-start"
					onclick={() => git.connect()}
					disabled={git.busy !== null}
				>
					<GithubMark /> Connect GitHub
				</Button>
			</div>
		{:else if !git.linked}
			<form
				class="flex flex-col gap-3 p-4"
				onsubmit={(e) => {
					e.preventDefault();
					if (repo && branch) void git.link(repo, branch);
				}}
			>
				<p class="text-muted-foreground">Pick the repository and branch this project syncs with.</p>
				{#if git.repositories === null}
					<div class="flex justify-center p-2"><Spinner class="size-4" /></div>
				{:else if git.repositories.length === 0}
					<p class="text-muted-foreground">
						The TexInk app cannot see any of your repositories yet.
					</p>
				{:else}
					<label class="flex flex-col gap-1.5">
						<span class="text-xs font-medium">Repository</span>
						<Select bind:value={repoId} onchange={pickRepo} aria-label="Repository">
							<option value="" disabled>Choose a repository</option>
							{#each git.repositories as r (r.id)}
								<option value={String(r.id)}>{r.full_name}</option>
							{/each}
						</Select>
					</label>
					<label class="flex flex-col gap-1.5">
						<span class="text-xs font-medium">Branch</span>
						<Select
							bind:value={branch}
							disabled={!repo || git.branches.length === 0}
							aria-label="Branch"
						>
							{#if git.branches.length === 0}<option value="">—</option>{/if}
							{#each git.branches as b (b)}
								<option value={b}>{b}</option>
							{/each}
						</Select>
					</label>
					<Button
						type="submit"
						size="sm"
						class="self-start"
						disabled={!repo || !branch || git.busy !== null}
					>
						<GitBranchIcon /> Link repository
					</Button>
				{/if}
				<button
					type="button"
					class="text-muted-foreground hover:text-foreground self-start text-xs underline underline-offset-2"
					onclick={() => git.connect(true)}
				>
					Install the TexInk app on more repositories
				</button>
			</form>
		{:else}
			{@const link = git.linked}
			{@const status = git.status}
			<div class="flex flex-col gap-1 border-b px-3 py-2.5">
				<a
					href={link.html_url}
					target="_blank"
					rel="noopener"
					class="flex min-w-0 items-center gap-1.5 font-medium hover:underline"
					data-testid="git-repo"
				>
					<GithubMark class="size-3.5 shrink-0" />
					<span class="truncate">{link.owner}/{link.repo}</span>
				</a>
				<span class="text-muted-foreground flex items-center gap-1.5 text-xs">
					<GitBranchIcon class="size-3.5" />
					<span class="font-mono">{link.branch}</span>
					{#if link.synced_at}· synced {formatRelative(link.synced_at)}{:else}· never synced{/if}
				</span>
			</div>

			{#if link.state === 'unavailable'}
				<p class="m-3 rounded-md bg-amber-500/10 p-2 text-xs text-amber-800 dark:text-amber-300">
					The TexInk app lost access to this repository. Install it again, then check for changes.
				</p>
			{/if}
			{#if git.notice}
				<p
					class="m-3 mb-0 flex items-start gap-2 rounded-md bg-emerald-500/10 p-2 text-xs text-emerald-800 dark:text-emerald-300"
					role="status"
					data-testid="git-notice"
				>
					<CircleCheckIcon class="mt-px size-3.5 shrink-0" />
					{git.notice}
				</p>
			{/if}

			{#if !status}
				<div class="flex justify-center p-6"><Spinner class="size-5" /></div>
			{:else}
				{#if status.must_pull}
					<p
						class="m-3 mb-1 flex items-start gap-2 rounded-md bg-sky-500/10 p-2 text-xs text-sky-900 dark:text-sky-200"
						data-testid="git-behind"
					>
						<ArrowDownToLineIcon class="mt-px size-3.5 shrink-0" />
						{link.base_commit
							? 'GitHub has new commits on this branch. Pull them before pushing.'
							: 'Pull once to bring the branch into the project before the first push.'}
					</p>
				{/if}
				{#if changes.length === 0}
					<div class="text-muted-foreground flex flex-col items-center gap-2 p-6 text-center">
						<CircleCheckIcon class="size-5" />
						The project and the branch are the same.
					</div>
				{/if}
				{#if conflicts.length}
					<p class="mx-3 mt-2 flex items-start gap-2 text-xs text-amber-800 dark:text-amber-300">
						<TriangleAlertIcon class="mt-px size-3.5 shrink-0" />
						Changed on both sides. Choose which version to keep for each file.
					</p>
				{/if}
				{@render section('Conflicts', conflicts, 'git-conflicts')}
				{@render section('From GitHub', incoming, 'git-incoming')}
				{@render section('Your changes', outgoing, 'git-outgoing')}
				{#if status.skipped.length}
					<p class="text-muted-foreground px-3 pb-3 text-xs">
						{status.skipped.length} file{status.skipped.length === 1 ? '' : 's'} on GitHub
						{status.skipped.length === 1 ? 'is' : 'are'} not synced (links, submodules or files over 50
						MB).
					</p>
				{/if}
			{/if}
		{/if}
	</div>

	{#if git.error && !git.reconnect}
		<p class="text-destructive border-t px-3 py-2 text-xs" role="alert">{git.error}</p>
	{/if}

	{#if git.ready && git.linked && git.status}
		{@const status = git.status}
		<div class="flex flex-col gap-2 border-t p-3">
			{#if status.to_pull + status.conflicts > 0 || status.must_pull}
				<Button
					variant={status.to_push > 0 && !status.must_pull ? 'outline' : 'default'}
					size="sm"
					disabled={git.busy !== null || git.unresolved > 0}
					onclick={() => git.pull()}
				>
					{#if git.busy === 'pull'}<Spinner class="size-4" />{:else}<ArrowDownToLineIcon />{/if}
					{git.unresolved > 0
						? `Choose for ${git.unresolved} conflict${git.unresolved === 1 ? '' : 's'}`
						: status.to_pull + status.conflicts > 0
							? `Pull ${status.to_pull + status.conflicts} from GitHub`
							: 'Pull'}
				</Button>
			{/if}
			{#if status.to_push > 0}
				<form class="flex flex-col gap-2" onsubmit={push}>
					<Textarea
						bind:value={message}
						rows={2}
						placeholder="Describe your changes"
						aria-label="Commit message"
						class="min-h-0 resize-none text-sm"
						disabled={status.must_pull}
					/>
					<Button
						type="submit"
						size="sm"
						disabled={git.busy !== null || status.must_pull || !message.trim()}
						title={status.must_pull ? 'Pull first' : undefined}
					>
						{#if git.busy === 'push'}<Spinner class="size-4" />{:else}<ArrowUpFromLineIcon />{/if}
						Push {status.to_push}
						{status.to_push === 1 ? 'change' : 'changes'}
					</Button>
				</form>
			{/if}
		</div>
	{/if}
</div>
