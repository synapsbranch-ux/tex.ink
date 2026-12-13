import { SITE_URL } from '#lib/site.ts';
import { templates } from '#lib/templates.server.ts';

export const GET = () => {
	const paths = [
		'/',
		'/pricing',
		'/templates',
		...templates().map((t) => `/templates/${t.slug}`),
		'/terms',
		'/privacy'
	];
	const body = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${paths.map((p) => `\t<url><loc>${SITE_URL}${p === '/' ? '' : p}</loc></url>`).join('\n')}
</urlset>
`;
	return new Response(body, { headers: { 'content-type': 'application/xml' } });
};

export const prerender = true;
