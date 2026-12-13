import { templates } from '#lib/templates.server.ts';

export const load = () => ({
	templates: templates().map(({ slug, name, category }) => ({ slug, name, category }))
});
