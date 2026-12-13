import { SITE_URL } from '#lib/site.ts';

export const GET = () =>
	new Response(`User-agent: *\nAllow: /\n\nSitemap: ${SITE_URL}/sitemap.xml\n`, {
		headers: { 'content-type': 'text/plain' }
	});

export const prerender = true;
