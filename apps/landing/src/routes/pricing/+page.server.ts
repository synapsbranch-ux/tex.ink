import { plans } from '#lib/plans.server.ts';

export const load = async ({ fetch }) => ({ plans: await plans(fetch) });
