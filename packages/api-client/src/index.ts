export {
	createApiClient,
	setAuthHeaders,
	type ApiClient,
	type ApiClientOptions,
	type TokenSource
} from './client';
export { ApiError, type ErrorCode } from './errors';
export { OidcSession, type OidcConfig, type SessionStore } from './oidc';
export type { components, paths } from './schema';

import type { components } from './schema';

/** Shorthand for a schema type: `Schema<'Project'>`. */
export type Schema<Name extends keyof components['schemas']> = components['schemas'][Name];
export { postEventStream, SseParser, type EventStreamOptions, type SseEvent } from './sse';
