<script lang="ts">
	// TexInk's assistant mark: a pen nib (the assistant writes with you),
	// instead of a generic AI sparkle. Sized and coloured like Lucide icons.
	let { class: className = 'size-4' }: { class?: string } = $props();
</script>

<svg
	class={className}
	viewBox="0 0 24 24"
	fill="none"
	stroke="currentColor"
	stroke-width="1.75"
	stroke-linecap="round"
	stroke-linejoin="round"
	aria-hidden="true"
>
	<path d="M12 21.5 6.4 11.8 9 3.5h6l2.6 8.3Z" />
	<circle cx="12" cy="11.2" r="1.5" />
	<path d="M12 12.7v8.8" />
</svg>
