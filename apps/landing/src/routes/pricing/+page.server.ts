import { lifetimeOffer, plans } from '#lib/plans.server.ts';

export const load = async ({ fetch }) => ({
	plans: await plans(fetch),
	lifetime: await lifetimeOffer(fetch)
});
