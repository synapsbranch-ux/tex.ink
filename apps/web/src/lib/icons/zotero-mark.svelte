<script lang="ts">
	// A Z on Zotero red, for buttons and cards about Zotero. Sized like
	// Lucide icons.
	let { class: className = 'size-4' }: { class?: string } = $props();
</script>

<svg class={className} viewBox="0 0 24 24" aria-hidden="true">
	<rect width="24" height="24" rx="5" fill="#cc2936" />
	<path d="M7 6.5h10v2.3L10.4 15.2H17v2.3H7v-2.3l6.6-6.4H7z" fill="#fff" />
</svg>
