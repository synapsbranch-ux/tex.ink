<script lang="ts">
	import LegalPage from '#lib/legal-page.svelte';
	import Seo from '#lib/seo.svelte';
	import { CONTACT_EMAIL } from '#lib/site.ts';
</script>

<Seo title="Privacy policy" description="What TexInk collects, why, and who it shares it with." />

<LegalPage title="Privacy policy" updated="13 December 2026">
	<p>
		This policy explains what we collect when you use TexInk, why, and what you can do about it. We
		collect only what the service needs, and we do not sell your data.
	</p>

	<h2>What we collect</h2>
	<ul>
		<li><strong>Account:</strong> your name, email address and sign-in identifier.</li>
		<li>
			<strong>Your projects:</strong> files, comments, chat messages, history and compile results.
		</li>
		<li>
			<strong>Usage:</strong> compile and AI usage counts, to apply plan limits, and logs kept for security
			and debugging.
		</li>
		<li>
			<strong>Orders:</strong> the delivery address and contact details of printed copies you order.
		</li>
		<li>
			<strong>Connected services:</strong> tokens for GitHub and Zotero when you connect them, stored
			encrypted.
		</li>
	</ul>

	<h2>Who we share it with</h2>
	<ul>
		<li><strong>Stripe</strong>, to take payments. We never see your card number.</li>
		<li><strong>Our print partner (Lulu)</strong>, to print and ship the copies you order.</li>
		<li>
			<strong>OpenRouter and the model provider you use</strong>, only the parts of a project the
			assistant needs for your request.
		</li>
		<li><strong>GitHub and Zotero</strong>, only when you connect them, to sync what you ask.</li>
		<li><strong>Our hosting and email providers</strong>, to run the service and send email.</li>
	</ul>
	<p>The people you share a project with see that project, its comments and its history.</p>

	<h2>Cookies</h2>
	<p>
		We use only what signing in needs. There are no advertising or tracking cookies on this site or
		in the app.
	</p>

	<h2>How long we keep it</h2>
	<p>
		Projects are kept until you delete them for good from the trash. When you delete your account,
		we delete your data, except records we must keep by law, such as invoices.
	</p>

	<h2>Your rights</h2>
	<p>
		You can download your projects, correct your details and delete your account from your account
		settings. To ask for a copy of your data, or for anything else about your privacy, write to
		<a href="mailto:{CONTACT_EMAIL}">{CONTACT_EMAIL}</a>.
	</p>
</LegalPage>
