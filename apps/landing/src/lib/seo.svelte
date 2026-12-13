<script lang="ts">
	import { page } from '$app/state';

	import { SITE_URL } from './site.ts';

	// Title, description, canonical link and social cards for one page.

	let {
		title,
		description,
		image = '/og.png'
	}: { title: string; description: string; image?: string } = $props();

	const full = $derived(title === 'TexInk' ? title : `${title} · TexInk`);
	const url = $derived(`${SITE_URL}${page.url.pathname === '/' ? '' : page.url.pathname}`);
	const imageUrl = $derived(image.startsWith('http') ? image : `${SITE_URL}${image}`);
</script>

<svelte:head>
	<title>{full}</title>
	<meta name="description" content={description} />
	<link rel="canonical" href={url} />
	<meta property="og:type" content="website" />
	<meta property="og:site_name" content="TexInk" />
	<meta property="og:title" content={full} />
	<meta property="og:description" content={description} />
	<meta property="og:url" content={url} />
	<meta property="og:image" content={imageUrl} />
	<meta name="twitter:card" content="summary_large_image" />
	<meta name="twitter:title" content={full} />
	<meta name="twitter:description" content={description} />
	<meta name="twitter:image" content={imageUrl} />
</svelte:head>
