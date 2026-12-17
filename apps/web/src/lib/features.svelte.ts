import { session } from './session.svelte.ts';

/** Feature flags turned on for the signed-in person, from `/me/features`.
 * Gate unfinished work with `features.has('key')`. */
class Features {
	#flags = $state<string[]>([]);
	#loaded = false;

	has(key: string): boolean {
		return this.#flags.includes(key);
	}

	/** Loads the flags once per page load; call again with `force` after a change. */
	async load(force = false): Promise<void> {
		if (this.#loaded && !force) return;
		this.#loaded = true;
		try {
			const { data } = await session.api.GET('/api/v1/me/features');
			this.#flags = data?.flags ?? [];
		} catch {
			// No flags is the safe default.
			this.#flags = [];
		}
	}

	reset(): void {
		this.#flags = [];
		this.#loaded = false;
	}
}

export const features = new Features();
