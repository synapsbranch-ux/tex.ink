import type { Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

export type ModelSettings = Schema<'ModelSettings'>;
export type ModelOption = Schema<'ModelOption'>;
export type ModelSlot = 'agent' | 'quick' | 'image';

/** What each slot is for, as shown to people. */
export const SLOTS: { slot: ModelSlot; label: string; hint: string; kind: 'text' | 'image' }[] = [
	{
		slot: 'agent',
		label: 'Assistant and agent',
		hint: 'Chats about your project, writes and fixes LaTeX, draws figure code.',
		kind: 'text'
	},
	{
		slot: 'quick',
		label: 'Quick edits',
		hint: 'Rephrase, shorten, fix grammar and the other actions of the AI menu.',
		kind: 'text'
	},
	{
		slot: 'image',
		label: 'Images',
		hint: 'Pictures made from a description, saved to images/.',
		kind: 'image'
	}
];

/** The member's AI model choices, shared by the account page and the assistant. */
class AiModels {
	settings = $state<ModelSettings | null>(null);
	error = $state<string | null>(null);
	saving = $state(false);
	private loading: Promise<void> | null = null;

	load(force = false): Promise<void> {
		if (!force && this.loading) return this.loading;
		this.loading = (async () => {
			try {
				const { data } = await session.api.GET('/api/v1/me/ai-models');
				if (data) this.settings = data;
			} catch (e) {
				this.error = message(e);
			}
		})();
		return this.loading;
	}

	/** The option for a model id, if it is in the list. */
	option(id: string | null | undefined): ModelOption | undefined {
		return this.settings?.options.find((o) => o.id === id);
	}

	/** Chooses a model for one slot; `null` goes back to the default. */
	async choose(slot: ModelSlot, id: string | null): Promise<boolean> {
		const current = this.settings?.chosen ?? {};
		this.saving = true;
		this.error = null;
		try {
			const { data } = await session.api.PUT('/api/v1/me/ai-models', {
				body: { ...current, [slot]: id }
			});
			if (data) this.settings = data;
			return true;
		} catch (e) {
			this.error = message(e);
			return false;
		} finally {
			this.saving = false;
		}
	}
}

export const aiModels = new AiModels();
