import { Chat } from '@ai-sdk/svelte';
import type { Schema } from '@texink/api-client';
import { DefaultChatTransport, type DynamicToolUIPart, type UIMessage } from 'ai';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

type Conversation = Schema<'Conversation'>;

/** Where the assistant's changes go. */
export type AssistantMode = 'agent' | 'suggest' | 'ask';

export interface AssistantMetadata {
	conversation_id?: string;
	title?: string;
	mode?: AssistantMode;
	/** On user messages: the open file and how many lines were selected. */
	file?: string | null;
	lines?: number;
	millicredits?: number;
	credits?: Schema<'CreditBalance'>;
}

/** Data parts the server streams besides text and tools. */
export type AssistantData = {
	edit: { file_id: string; path: string; line: number };
	undo: { message_id: string; files: string[]; undone?: boolean };
	suggestions: { count: number; conflicts: number; files: string[] };
};

export type AssistantMessage = UIMessage<AssistantMetadata, AssistantData>;

/** What a tool reports when done. */
export interface ToolOutput {
	ok: boolean;
	summary: string;
	detail?: {
		path?: string;
		line?: number;
		added?: number;
		removed?: number;
		preview?: string[];
		more?: number;
	} | null;
}

/** What the user is pointing at when they send a message. */
export interface EditorContext {
	file: string | null;
	selection: string | null;
	/** Lines the selection covers, for the chip in the prompt box. */
	lines: number;
	/** Files pointed at with `@`; their text goes along. */
	files?: string[];
}

/**
 * The AI assistant of one project, on the AI SDK's Chat: the member's
 * conversations, the running turn streamed from the server (UI message
 * stream protocol), and the agent's live edits, which the editor follows.
 */
export class Assistant {
	conversations = $state<Conversation[]>([]);
	conversationId = $state<string | null>(null);
	mode = $state<AssistantMode>('agent');
	/** Follow the agent's edits in the editor. */
	follow = $state(true);
	error = $state<string | null>(null);
	/** Replaced when another conversation opens. */
	chat = $state.raw<Chat<AssistantMessage>>(null as unknown as Chat<AssistantMessage>);

	private pending: { text: string; context: EditorContext; mode: AssistantMode } | null = null;

	constructor(private readonly ws: Workspace) {
		this.chat = this.makeChat([]);
	}

	private makeChat(messages: AssistantMessage[]): Chat<AssistantMessage> {
		return new Chat<AssistantMessage>({
			messages,
			experimental_queue: true,
			transport: new DefaultChatTransport<AssistantMessage>({
				api: `/api/v1/projects/${this.ws.id}/ai/agent`,
				fetch: (input, init) => session.authedFetch(input, init),
				prepareSendMessagesRequest: ({ messages: list }) => {
					const last = list[list.length - 1];
					const text =
						this.pending?.text ??
						(last?.parts ?? []).map((p) => (p.type === 'text' ? p.text : '')).join('');
					const context = this.pending?.context;
					return {
						body: {
							conversation_id: this.conversationId,
							message: text,
							file: context?.file ?? null,
							selection: context?.selection || null,
							files: context?.files ?? [],
							mode: this.pending?.mode ?? this.mode
						}
					};
				}
			}),
			onData: (part) => {
				if (part.type === 'data-edit' && this.follow) {
					const data = part.data as AssistantData['edit'];
					this.ws.revealPath(data.path, data.line);
				}
			},
			onFinish: ({ message: answer }) => {
				const meta = answer.metadata;
				if (meta?.conversation_id && meta.conversation_id !== this.conversationId) {
					this.conversationId = meta.conversation_id;
				}
				if (meta?.credits && this.ws.ai.status) {
					this.ws.ai.status = { ...this.ws.ai.status, credits: meta.credits };
				}
				void this.loadList();
			},
			onError: (e) => {
				this.error = readError(e);
			}
		});
	}

	get running() {
		return this.chat.status === 'submitted' || this.chat.status === 'streaming';
	}

	get messages(): AssistantMessage[] {
		return this.chat.messages;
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
		void this.chat.stop();
		this.error = null;
		try {
			const { data } = await session.api.GET(
				'/api/v1/projects/{id}/ai/conversations/{conversation}',
				{ params: { path: { id: this.ws.id, conversation: id } } }
			);
			if (!data) return;
			this.conversationId = id;
			this.chat = this.makeChat(data.messages.map(toUiMessage));
		} catch (e) {
			this.error = message(e);
		}
	}

	newChat() {
		void this.chat.stop();
		this.conversationId = null;
		this.error = null;
		this.chat = this.makeChat([]);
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

	/** Sends a message (queued if a turn is running). */
	async send(text: string, context: EditorContext) {
		const content = text.trim();
		if (!content) return;
		this.error = null;
		// The agent reads the project as stored: store every keystroke first.
		if (this.ws.provider && this.ws.status === 'connected') {
			await this.ws.provider.save().catch(() => undefined);
		}
		this.pending = { text: content, context, mode: this.effectiveMode };
		await this.chat.sendMessage({
			text: content,
			metadata: { mode: this.effectiveMode, file: context.file, lines: context.lines }
		});
	}

	stop() {
		void this.chat.stop();
	}

	/** The mode the server will use for this member. */
	get effectiveMode(): AssistantMode {
		if (!this.ws.canSuggest) return 'ask';
		if (this.mode === 'agent' && !this.ws.canEdit) return 'suggest';
		return this.mode;
	}

	/** Puts back what a live turn changed. */
	async undo(messageId: string) {
		const conversation = this.conversationId;
		if (!conversation) return;
		this.error = null;
		try {
			const { data } = await session.api.POST(
				'/api/v1/projects/{id}/ai/conversations/{conversation}/messages/{message}/undo',
				{ params: { path: { id: this.ws.id, conversation, message: messageId } } }
			);
			for (const m of this.chat.messages) {
				for (const p of m.parts) {
					if (p.type === 'data-undo' && p.data.message_id === messageId) p.data.undone = true;
				}
			}
			this.chat.messages = [...this.chat.messages];
			if (data && data.conflicts > 0) {
				this.error = `${data.conflicts} change(s) were kept because someone edited the same lines since.`;
			}
		} catch (e) {
			this.error = message(e);
		}
	}
}

/** A stored message as the chat shows it. */
function toUiMessage(m: Schema<'ChatMessage'>): AssistantMessage {
	const parts: AssistantMessage['parts'] = [];
	const steps = (m.steps ?? []) as unknown as {
		tool: string;
		ok: boolean;
		summary: string;
		detail?: ToolOutput['detail'];
	}[];
	steps.forEach((s, i) => {
		if (s.tool === 'suggestions') return;
		const part: DynamicToolUIPart = {
			type: 'dynamic-tool',
			toolName: s.tool,
			toolCallId: `${m.id}-${i}`,
			state: 'output-available',
			input: {},
			output: { ok: s.ok, summary: s.summary, detail: s.detail ?? null } satisfies ToolOutput
		};
		parts.push(part);
	});
	if (m.content) parts.push({ type: 'text', text: m.content });
	if (m.undoable || m.undone) {
		parts.push({
			type: 'data-undo',
			data: { message_id: m.id, files: [], undone: m.undone }
		});
	}
	return { id: m.id, role: m.role === 'assistant' ? 'assistant' : 'user', parts };
}

function readError(e: Error): string {
	// The transport puts the response body in the message.
	try {
		const body = JSON.parse(e.message) as { error?: { code?: string; message?: string } };
		if (body.error?.code === 'insufficient_credits') return 'No AI credits left this month.';
		if (body.error?.message) return body.error.message;
	} catch {
		// Not JSON.
	}
	return e.message || 'The assistant stopped.';
}
