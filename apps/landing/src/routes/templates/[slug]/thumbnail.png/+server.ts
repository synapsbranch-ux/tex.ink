import { templateAsset, templates } from '#lib/templates.server.ts';

export const entries = () => templates().map(({ slug }) => ({ slug }));

export const GET = ({ params }) =>
	new Response(new Uint8Array(templateAsset(params.slug, 'thumbnail.png')), {
		headers: { 'content-type': 'image/png' }
	});

export const prerender = true;
