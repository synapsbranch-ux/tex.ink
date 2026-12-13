<script lang="ts">
	import SearchIcon from '@lucide/svelte/icons/search';
	import { Input } from '@texink/ui';

	interface Props {
		value: string;
		placeholder: string;
		label: string;
		onSearch: (value: string) => void;
	}

	let { value = $bindable(), placeholder, label, onSearch }: Props = $props();
	let timer: ReturnType<typeof setTimeout> | undefined;

	function changed() {
		clearTimeout(timer);
		timer = setTimeout(() => onSearch(value.trim()), 250);
	}
</script>

<form
	role="search"
	class="relative w-full sm:max-w-sm"
	onsubmit={(e) => {
		e.preventDefault();
		clearTimeout(timer);
		onSearch(value.trim());
	}}
>
	<SearchIcon
		class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
		aria-hidden="true"
	/>
	<Input type="search" class="pl-8" aria-label={label} {placeholder} bind:value oninput={changed} />
</form>
