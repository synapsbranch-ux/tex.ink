// The app runs in the browser only: texink-server serves the built files
// and every page talks to the API with the signed-in user's token.
export const ssr = false;
export const prerender = false;
