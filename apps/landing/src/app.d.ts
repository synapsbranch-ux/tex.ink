// See https://svelte.dev/docs/kit/types#app.d.ts
declare global {
	/** The web app (sign in, projects). */
	const __APP_URL__: string;
	/** This site's own address, for canonical links and the sitemap. */
	const __SITE_URL__: string;
	const __CONTACT_EMAIL__: string;
	/** The repository's `templates/` folder, read at build time. */
	const __TEMPLATES_DIR__: string;
	namespace App {
		// interface Error {}
	}
}

export {};
