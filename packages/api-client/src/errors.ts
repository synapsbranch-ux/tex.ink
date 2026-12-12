import type { components } from './schema';

export type ErrorCode = components['schemas']['ErrorCode'];

/** A failed API call. `code` is stable; match on it, not on `message`. */
export class ApiError extends Error {
	readonly code: ErrorCode | 'network' | 'timeout';
	readonly status: number;
	/** For `limit_reached` and `feature_not_in_plan`: the limit's name. */
	readonly limit: string | null;

	constructor(
		code: ErrorCode | 'network' | 'timeout',
		message: string,
		status: number,
		limit: string | null = null
	) {
		super(message);
		this.name = 'ApiError';
		this.code = code;
		this.status = status;
		this.limit = limit;
	}

	/** Builds an error from a response and its parsed body, if any. */
	static fromResponse(response: Response, body: unknown): ApiError {
		const detail = (body as { error?: { code?: string; message?: string; limit?: string | null } })
			?.error;
		if (detail && typeof detail.code === 'string' && typeof detail.message === 'string') {
			return new ApiError(
				detail.code as ErrorCode,
				detail.message,
				response.status,
				detail.limit ?? null
			);
		}
		return new ApiError(
			response.status >= 500 ? 'internal' : 'bad_request',
			response.statusText || `HTTP ${response.status}`,
			response.status
		);
	}
}
