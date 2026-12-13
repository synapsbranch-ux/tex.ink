<script lang="ts">
	import LegalPage from '#lib/legal-page.svelte';
	import Seo from '#lib/seo.svelte';
	import { CONTACT_EMAIL } from '#lib/site.ts';
</script>

<Seo title="Terms of service" description="The terms for using TexInk." />

<LegalPage title="Terms of service" updated="13 December 2026">
	<p>
		These terms cover your use of TexInk, the website and the app. By creating an account you agree
		to them. If you use TexInk for an organisation, you accept them on its behalf.
	</p>

	<h2>Your account</h2>
	<p>
		You sign in with an account you control. Keep it secure and tell us at
		<a href="mailto:{CONTACT_EMAIL}">{CONTACT_EMAIL}</a> if you think someone else has used it. You are
		responsible for what happens under your account.
	</p>

	<h2>Your content</h2>
	<p>
		Your projects stay yours. You give us the permission we need to store, compile, display and
		share them as you direct, and nothing more. The people you invite can see, comment on or edit a
		project according to the role you give them. You can download or delete your projects at any
		time.
	</p>

	<h2>Acceptable use</h2>
	<ul>
		<li>Do not upload content you have no right to share, or that is unlawful.</li>
		<li>
			Do not try to break, overload or get around the limits of the service, including the compile
			sandbox.
		</li>
		<li>Do not use TexInk to send spam or to harm other people.</li>
	</ul>
	<p>We may suspend accounts that break these rules, and will tell you why when we can.</p>

	<h2>AI features</h2>
	<p>
		The assistant sends the parts of your project it needs to an AI model provider through
		OpenRouter. Its answers can be wrong: check them before you rely on them. When you use your own
		OpenRouter key, the provider bills that key directly and its terms also apply.
	</p>

	<h2>Plans and payments</h2>
	<p>
		Paid plans renew each month or year until you cancel; cancelling stops the next renewal.
		Payments go through Stripe. Prices may change; we will tell you before a change applies to you.
	</p>

	<h2>Printed copies</h2>
	<p>
		Printed copies are made and shipped by our print partner. You see the full price, with shipping,
		before you pay. An order can be cancelled for a full refund until it goes to print. If a copy
		arrives damaged or misprinted, write to us and we will reprint it or refund it.
	</p>

	<h2>Availability and liability</h2>
	<p>
		We work to keep TexInk running and your work safe, but we provide it as it is, without
		guarantees. As far as the law allows, we are not liable for indirect losses, and our liability
		is limited to what you paid us in the twelve months before the claim.
	</p>

	<h2>Changes and ending</h2>
	<p>
		We may update these terms and will tell you of important changes before they apply. You can stop
		using TexInk and delete your account at any time from your account settings.
	</p>

	<h2>Contact</h2>
	<p>Questions about these terms: <a href="mailto:{CONTACT_EMAIL}">{CONTACT_EMAIL}</a>.</p>
</LegalPage>
