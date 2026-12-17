<script lang="ts">
	import { Switch } from '@texink/ui';

	// The two kinds of email people choose themselves. Product news is
	// opt-in: off until the person turns it on.

	let {
		productNews,
		tips,
		onChange
	}: {
		productNews: boolean;
		tips: boolean;
		onChange: (field: 'product_news' | 'tips', value: boolean) => void;
	} = $props();
</script>

<div class="grid gap-4 text-sm" data-testid="email-choices">
	<div class="flex items-start justify-between gap-4">
		<label for="email-news" class="grid gap-0.5">
			<span class="font-medium">Product news</span>
			<span class="text-muted-foreground text-xs">
				New features and the occasional offer, a few times a year at most.
			</span>
		</label>
		<Switch
			id="email-news"
			checked={productNews}
			onCheckedChange={(v: boolean) => onChange('product_news', v)}
		/>
	</div>
	<div class="flex items-start justify-between gap-4">
		<label for="email-tips" class="grid gap-0.5">
			<span class="font-medium">Tips to get started</span>
			<span class="text-muted-foreground text-xs">A few short emails while you are new.</span>
		</label>
		<Switch id="email-tips" checked={tips} onCheckedChange={(v: boolean) => onChange('tips', v)} />
	</div>
	<p class="text-muted-foreground text-xs">
		Emails about your account, payments, invitations and support answers are always sent.
	</p>
</div>
