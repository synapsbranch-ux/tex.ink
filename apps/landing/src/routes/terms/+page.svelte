<script lang="ts">
	import LegalPage from '#lib/legal-page.svelte';
	import Seo from '#lib/seo.svelte';
	import { CONTACT_EMAIL } from '#lib/site.ts';
</script>

<Seo title="Terms of service" description="The terms for using TexInk." />

<LegalPage title="Terms of service" updated="17 December 2026">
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
		Lifetime licences are paid once (see below). Payments go through Stripe. Prices may change; we
		will tell you before a change applies to you.
	</p>

	<h2 id="lifetime">Lifetime licences</h2>
	<p>
		A lifetime licence is a single payment for the Solo, Duo or Team tier, with no subscription.
		Only a limited number are sold.
	</p>
	<h3>What you get</h3>
	<ul>
		<li>
			Access to TexInk in the tier you bought, for the life of the product, with no further charge.
		</li>
		<li>Every update to the features of your tier, new features of that tier included.</li>
		<li>
			AI credits every month, and unlimited use of the assistant with your own AI key (billed by
			your provider).
		</li>
		<li>
			A full refund within 60 days of purchase, with no reason needed, from your plan page or by
			writing to us.
		</li>
		<li>An upgrade to a higher tier at any time, paying only the difference.</li>
		<li>
			An export of your projects at any time, and the commitment to give them back to you if the
			service closes.
		</li>
	</ul>
	<h3>Limits</h3>
	<ul>
		<li>
			Fair quotas apply to each account: monthly AI credits, compile time, and storage (Solo 5 GB,
			Duo 15 GB, Team 50 GB). Licences on the same team add up, to at most 10 people.
		</li>
		<li>
			Separate future products and premium add-ons with a high running cost (such as printed copies
			or unlimited AI) are not included.
		</li>
		<li>
			The licence is personal and cannot be transferred or resold. Accounts may not be shared, and
			automated or abusive use is not allowed.
		</li>
		<li>“Lifetime” means the lifetime of the product, not of the buyer.</li>
		<li>
			In case of fraud or abuse we may end a licence, refunding the unused part in proportion to the
			time it was used.
		</li>
	</ul>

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
