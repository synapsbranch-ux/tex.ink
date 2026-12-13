import { error } from '@sveltejs/kit';

import { template, templates } from '#lib/templates.server.ts';

export const entries = () => templates().map(({ slug }) => ({ slug }));

export const load = ({ params }) => {
	const found = template(params.slug);
	if (!found) error(404, 'No such template');
	const others = templates()
		.filter((t) => t.slug !== found.slug)
		.sort((a, b) => Number(b.category === found.category) - Number(a.category === found.category))
		.slice(0, 4)
		.map(({ slug, name }) => ({ slug, name }));
	return { template: found, others };
};
