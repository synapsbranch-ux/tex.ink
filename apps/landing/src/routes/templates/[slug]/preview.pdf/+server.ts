import { templateAsset, templates } from '#lib/templates.server.ts';

export const entries = () => templates().map(({ slug }) => ({ slug }));

export const GET = ({ params }) =>
	new Response(new Uint8Array(templateAsset(params.slug, 'preview.pdf')), {
		headers: { 'content-type': 'application/pdf' }
	});

export const prerender = true;
