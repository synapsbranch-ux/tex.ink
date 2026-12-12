import { ApiError, type Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

type Conversation = Schema<'Conversation'>;

export interface AssistantStep {
	tool: string;
	summary: string;
	/** Undefined while the tool runs. */
	ok?: boolean;
}

export interface AssistantMessage {
	id: string;
	role: 'user' | 'assistant';
	content: string;
	steps: AssistantStep[];
}

/**
 * The AI assistant of one project: the member's conversations and the
 * running turn, streamed from the server. The agent never changes the
 * text: what it changes arrives as suggestions in the Review tab.
 */
export class Assistant {
	conversations = $state<Conversation[]>([]);
	conversationId = $state<string | null>(null);
	messages = $state<AssistantMessage[]>([]);
	running = $state(false);
	error = $state<string | null>(null);
	/** Suggestions the last turn made, to point at the Review tab. */
	suggested = $state(0);
	/** Millicredits the last turn cost. */
	spent = $state<number | null>(null);

	private abort: AbortController | null = null;
	private seq = 0;

	constructor(private readonly ws: Workspace) {}

	private nextId() {
		return `local-${++this.seq}`;
	}

	async loadList() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/ai/conversations', {
				params: { path: { id: this.ws.id } }
			});
			this.conversations = data ?? [];
		} catch (e) {
			this.error = message(e);
		}
	}

	async open(id: string) {
		this.stop();
		this.error = null;
		this.suggested = 0;
		try {
			const { data } = await session.api.GET(
				'/api/v1/projects/{id}/ai/conversations/{conversation}',
				{ params: { path: { id: this.ws.id, conversation: id } } }
			);
			if (!data) return;
			this.conversationId = id;
			this.messages = data.messages.map((m) => ({
				id: m.id,
				role: m.role === 'assistant' ? 'assistant' : 'user',
				content: m.content,
				steps: (m.steps as AssistantStep[]) ?? []
			}));
		} catch (e) {
			this.error = message(e);
		}
	}

	newChat() {
		this.stop();
		this.conversationId = null;
		this.messages = [];
		this.error = null;
		this.suggested = 0;
		this.spent = null;
	}

	async remove(id: string) {
		try {
			await session.api.DELETE('/api/v1/projects/{id}/ai/conversations/{conversation}', {
				params: { path: { id: this.ws.id, conversation: id } }
			});
			this.conversations = this.conversations.filter((c) => c.id !== id);
			if (this.conversationId === id) this.newChat();
		} catch (e) {
			this.error = message(e);
		}
	}

	/** Sends a message; `file` and `selection` describe the editor. */
	async send(text: string, file: string | null, selection: string | null) {
		const content = text.trim();
		if (!content || this.running) return;
		this.error = null;
		this.suggested = 0;
		this.spent = null;
		this.running = true;
		this.messages.push({ id: this.nextId(), role: 'user', content, steps: [] });
		this.messages.push({ id: this.nextId(), role: 'assistant', content: '', steps: [] });
		// The reactive copy, so streamed changes show.
		const answer = this.messages[this.messages.length - 1] as AssistantMessage;
		const abort = new AbortController();
		this.abort = abort;
		// The agent reads the project as stored: store every keystroke first.
		if (this.ws.provider && this.ws.status === 'connected') {
			await this.ws.provider.save().catch(() => undefined);
		}
		try {
			await session.stream(
				`/api/v1/projects/${this.ws.id}/ai/agent`,
				{
					conversation_id: this.conversationId,
					message: content,
					file,
					selection: selection || null
				},
				(event) => {
					if (abort.signal.aborted) return;
					const data = JSON.parse(event.data) as Record<string, unknown>;
					switch (event.event) {
						case 'conversation': {
							const id = String(data.id);
							if (this.conversationId !== id) {
								this.conversationId = id;
								void this.loadList();
							}
							break;
						}
						case 'delta':
							answer.content += String(data.text ?? '');
							break;
						case 'tool':
							answer.steps.push({ tool: String(data.name), summary: String(data.summary) });
							break;
						case 'tool_done': {
							const step = answer.steps.findLast((s) => s.ok === undefined);
							if (step) {
								step.ok = Boolean(data.ok);
								step.summary = String(data.summary);
							}
							break;
						}
						case 'suggestions': {
							const count = Number(data.count ?? 0);
							this.suggested = count;
							const files = (data.files as string[] | undefined) ?? [];
							answer.steps.push({
								tool: 'suggestions',
								ok: true,
								summary: `Suggested ${count} change${count === 1 ? '' : 's'}${
									files.length ? ` in ${files.join(', ')}` : ''
								}`
							});
							break;
						}
						case 'done':
							answer.content = String(data.text ?? answer.content);
							this.spent = Number(data.millicredits ?? 0);
							if (this.ws.ai.status && data.credits) {
								this.ws.ai.status = {
									...this.ws.ai.status,
									credits: data.credits as Schema<'CreditBalance'>
								};
							}
							break;
						case 'error':
							this.error = String(data.message ?? 'the assistant stopped');
							break;
					}
				},
				abort.signal
			);
		} catch (e) {
			if (!abort.signal.aborted) {
				this.error =
					e instanceof ApiError && e.code === 'insufficient_credits'
						? 'No AI credits left this month.'
						: message(e);
			}
		} finally {
			if (this.abort === abort) {
				this.running = false;
				this.abort = null;
			}
			for (const step of answer.steps) step.ok ??= false;
		}
	}

	/** Stops following the answer. The server finishes the turn anyway. */
	stop() {
		this.abort?.abort();
		this.abort = null;
		this.running = false;
	}
}
