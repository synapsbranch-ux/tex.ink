<script lang="ts">
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';
	import BookMarkedIcon from '@lucide/svelte/icons/book-marked';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import HistoryIcon from '@lucide/svelte/icons/history';
	import KeyRoundIcon from '@lucide/svelte/icons/key-round';
	import MessageSquareTextIcon from '@lucide/svelte/icons/message-square-text';
	import PackageIcon from '@lucide/svelte/icons/package';
	import PlugIcon from '@lucide/svelte/icons/plug';
	import UsersIcon from '@lucide/svelte/icons/users';
	import { Button } from '@texink/ui';

	import PhoneFrame from '#lib/phone-frame.svelte';
	import Seo from '#lib/seo.svelte';
	import { START_URL } from '#lib/site.ts';
	import WindowFrame from '#lib/window-frame.svelte';

	let { data } = $props();

	const features = [
		{
			icon: UsersIcon,
			title: 'Write together, live',
			text: 'Everyone types in the same document at once and sees each other’s cursors. Share by invitation or by link, as editor, reviewer or reader.'
		},
		{
			icon: MessageSquareTextIcon,
			title: 'Comments and suggestions',
			text: 'Comment on a passage, suggest a change in tracked mode, and accept or reject it in one click. A chat for each project keeps everyone in the loop.'
		},
		{
			icon: HistoryIcon,
			title: 'Every version, kept',
			text: 'Go back to any earlier state of the project, compare two versions line by line, and name the ones that matter.'
		},
		{
			icon: GitBranchIcon,
			title: 'Git and GitHub',
			text: 'Connect a repository and push or pull with a commit message. Conflicts are shown side by side, never lost.'
		},
		{
			icon: BookMarkedIcon,
			title: 'Zotero citations',
			text: 'Link a Zotero library, search it from the editor and cite in a keystroke. The bibliography file stays in sync.'
		},
		{
			icon: PackageIcon,
			title: 'The whole of TeX Live',
			text: 'Thousands of packages, already installed. Search them from the editor, with documentation and completion as you type.'
		},
		{
			icon: KeyRoundIcon,
			title: 'Your models, your key',
			text: 'Pick the model the assistant uses, from Claude to GPT to Gemini, or bring your own OpenRouter key and pay the provider directly.'
		},
		{
			icon: PlugIcon,
			title: 'Works with your AI tools',
			text: 'Connect Claude, Cursor or any MCP client to your projects. Their edits arrive as suggestions you review.'
		}
	];
</script>

<Seo
	title="TexInk"
	description="Write LaTeX together in your browser, with an agent that fixes errors and writes alongside you. Real-time collaboration, the whole of TeX Live, and printed books delivered to your door."
/>

<!-- Hero -->
<section class="relative overflow-hidden">
	<div
		class="pointer-events-none absolute inset-x-0 top-0 -z-10 h-[38rem] bg-[radial-gradient(60%_60%_at_50%_0%,color-mix(in_oklab,var(--color-primary)_14%,transparent),transparent)]"
		aria-hidden="true"
	></div>
	<div class="mx-auto max-w-6xl px-4 pt-16 text-center sm:px-6 sm:pt-24">
		<h1 class="mx-auto max-w-3xl text-4xl font-semibold tracking-tight text-balance sm:text-6xl">
			LaTeX, written together.
		</h1>
		<p class="text-muted-foreground mx-auto mt-5 max-w-2xl text-lg text-balance sm:text-xl">
			Write, compile and share in your browser, with an agent that fixes errors and writes alongside
			you while you watch.
		</p>
		<div class="mt-8 flex flex-wrap items-center justify-center gap-3">
			<Button size="lg" href={START_URL}>Start writing, free</Button>
			<Button size="lg" variant="outline" href="/templates">Browse templates</Button>
		</div>
		<p class="text-muted-foreground mt-3 text-sm">No installation. No credit card.</p>
	</div>
	<div class="mx-auto mt-14 max-w-6xl px-4 sm:px-6">
		<WindowFrame
			src="/shots/editor.webp"
			alt="The TexInk editor: LaTeX source on the left, the compiled PDF on the right"
			width={1600}
			height={1000}
			eager
		/>
	</div>
</section>

<!-- Agent -->
<section id="features" class="scroll-mt-16">
	<div
		class="mx-auto grid max-w-6xl items-center gap-10 px-4 py-24 sm:px-6 lg:grid-cols-[1fr_1.6fr]"
	>
		<div>
			<p class="text-primary text-sm font-medium">The assistant</p>
			<h2 class="mt-2 text-3xl font-semibold tracking-tight text-balance sm:text-4xl">
				An agent that knows LaTeX.
			</h2>
			<p class="text-muted-foreground mt-4 text-lg">
				Ask for a table, a figure, a new section or a fix. The agent reads your project, edits the
				document live while you watch, and compiles to check its work.
			</p>
			<ul class="text-muted-foreground mt-6 grid gap-3">
				<li>
					<strong class="text-foreground">Undo any turn</strong> in one step, or ask it to suggest changes
					for you to review instead.
				</li>
				<li>
					<strong class="text-foreground">Fix with AI</strong> from any compile error, with an explanation
					of what went wrong.
				</li>
				<li>
					<strong class="text-foreground">Figures and images</strong> drawn in TikZ or generated, saved
					in your project.
				</li>
			</ul>
		</div>
		<WindowFrame
			src="/shots/agent.webp"
			alt="The assistant panel after fixing a compile error, showing the change it made"
			width={1600}
			height={1000}
		/>
	</div>
</section>

<!-- Feature grid -->
<section class="bg-muted/40 border-y">
	<div class="mx-auto max-w-6xl px-4 py-24 sm:px-6">
		<h2 class="max-w-2xl text-3xl font-semibold tracking-tight text-balance sm:text-4xl">
			Everything a paper, a thesis or a book needs.
		</h2>
		<div class="mt-12 grid gap-x-8 gap-y-10 sm:grid-cols-2 lg:grid-cols-4">
			{#each features as feature (feature.title)}
				<div>
					<feature.icon class="text-primary size-5" aria-hidden="true" />
					<h3 class="mt-3 font-medium">{feature.title}</h3>
					<p class="text-muted-foreground mt-1.5 text-sm leading-relaxed">{feature.text}</p>
				</div>
			{/each}
		</div>
	</div>
</section>

<!-- Templates -->
<section>
	<div class="mx-auto max-w-6xl px-4 py-24 sm:px-6">
		<div class="flex flex-wrap items-end justify-between gap-4">
			<div>
				<p class="text-primary text-sm font-medium">Templates</p>
				<h2 class="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">
					Start from a page that already compiles.
				</h2>
			</div>
			<a
				href="/templates"
				class="text-primary inline-flex items-center gap-1 text-sm font-medium hover:underline"
			>
				All templates <ArrowRightIcon class="size-4" />
			</a>
		</div>
		<ul class="mt-10 grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-5">
			{#each data.templates.slice(0, 5) as t (t.slug)}
				<li>
					<a href="/templates/{t.slug}" class="group block">
						<span
							class="bg-muted/50 relative block aspect-[3/4] overflow-hidden rounded-lg border transition-shadow group-hover:shadow-md"
						>
							<img
								src="/templates/{t.slug}/thumbnail.png"
								alt=""
								loading="lazy"
								class="absolute inset-0 m-auto max-h-[calc(100%-1rem)] max-w-[calc(100%-1rem)] rounded-sm bg-white shadow-sm"
							/>
						</span>
						<span class="mt-2 block text-sm font-medium">{t.name}</span>
						<span class="text-muted-foreground block text-xs">{t.category}</span>
					</a>
				</li>
			{/each}
		</ul>
	</div>
</section>

<!-- Print -->
<section class="bg-neutral-950 text-neutral-50">
	<div
		class="mx-auto grid max-w-6xl items-center gap-10 px-4 py-24 sm:px-6 lg:grid-cols-[1fr_1.6fr]"
	>
		<div>
			<p class="text-sm font-medium text-neutral-400">Printed copies</p>
			<h2 class="mt-2 text-3xl font-semibold tracking-tight text-balance sm:text-4xl">
				From PDF to a book on your desk.
			</h2>
			<p class="mt-4 text-lg text-neutral-300">
				Order printed copies of any project: paperback or hardcover, colour or black and white.
				Design the cover with your own picture or one generated for you, pay with Stripe, and follow
				the delivery from the app.
			</p>
		</div>
		<WindowFrame
			src="/shots/print.webp"
			alt="Designing the cover of a printed book, with a picture and a live preview"
			width={1600}
			height={1000}
			class="border-neutral-800"
		/>
	</div>
</section>

<!-- Phone -->
<section>
	<div
		class="mx-auto grid max-w-5xl items-center gap-12 px-4 py-24 sm:px-6 md:grid-cols-[1fr_18rem]"
	>
		<div>
			<p class="text-primary text-sm font-medium">Anywhere</p>
			<h2 class="mt-2 text-3xl font-semibold tracking-tight text-balance sm:text-4xl">
				Read, review and fix on your phone.
			</h2>
			<p class="text-muted-foreground mt-4 text-lg">
				The editor, the PDF and the assistant fit a phone or a tablet. Answer a comment on the
				train, compile from the sofa.
			</p>
		</div>
		<PhoneFrame
			src="/shots/phone.webp"
			alt="A compiled paper in TexInk on a phone"
			class="mx-auto w-64 md:w-full"
		/>
	</div>
</section>

<!-- Closing -->
<section class="border-t">
	<div class="mx-auto max-w-6xl px-4 py-24 text-center sm:px-6">
		<h2 class="text-3xl font-semibold tracking-tight text-balance sm:text-5xl">
			Write. Compile. Share. Print.
		</h2>
		<p class="text-muted-foreground mx-auto mt-4 max-w-xl text-lg">
			Free to start, with plans for heavier use and for teams.
		</p>
		<div class="mt-8 flex flex-wrap items-center justify-center gap-3">
			<Button size="lg" href={START_URL}>Start writing, free</Button>
			<Button size="lg" variant="outline" href="/pricing">See pricing</Button>
		</div>
	</div>
</section>
