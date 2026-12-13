// Addresses the site links to, fixed at build time.

export const APP_URL = __APP_URL__.replace(/\/$/, '');
export const SITE_URL = __SITE_URL__.replace(/\/$/, '');
export const CONTACT_EMAIL = __CONTACT_EMAIL__;

/** Where "Start writing" goes: the app's projects page, which signs in first. */
export const START_URL = `${APP_URL}/projects`;

export const useTemplateUrl = (slug: string) => `${APP_URL}/projects?template=${slug}`;

export const money = (cents: number) =>
	cents % 100 === 0 ? `$${cents / 100}` : `$${(cents / 100).toFixed(2)}`;
