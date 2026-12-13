import type { Schema } from '@texink/api-client';

import type { Workspace } from '#lib/editor/workspace.svelte.ts';
import { message, session } from '#lib/session.svelte.ts';

export type PrintCatalog = Schema<'PrintCatalog'>;
export type PrintOptions = Schema<'PrintOptions'>;
export type ShippingAddress = Schema<'ShippingAddress'>;
export type PrintQuote = Schema<'PrintQuote'>;
export type PrintOrder = Schema<'PrintOrder'>;
export type CoverPreview = Schema<'CoverPreview'>;
export type OrderStatus = Schema<'OrderStatus'>;

export type PrintStep = 'book' | 'cover' | 'delivery';

/** Pictures a cover takes. */
export const COVER_IMAGE = /\.(png|jpe?g)$/i;
const MAX_COVER_BYTES = 50 * 1024 * 1024;
/** Pictures "Generate with AI" can follow, as the server allows. */
export const REFERENCE_IMAGE = /\.(png|jpe?g|webp)$/i;
export const MAX_REFERENCES = 4;
const MAX_REFERENCE_BYTES = 10 * 1024 * 1024;

const ADDRESS_KEY = 'texink-print-address';

/** Money in the order's currency, from cents. */
export function money(cents: number, currency: string) {
	try {
		return new Intl.NumberFormat(undefined, {
			style: 'currency',
			currency: currency.toUpperCase()
		}).format(cents / 100);
	} catch {
		return `${(cents / 100).toFixed(2)} ${currency.toUpperCase()}`;
	}
}

export const STATUS_LABELS: Record<OrderStatus, string> = {
	pending_payment: 'Waiting for payment',
	paid: 'Paid',
	submitted: 'With the printer',
	in_production: 'Printing',
	shipped: 'Shipped',
	canceled: 'Canceled',
	refunded: 'Refunded',
	failed: 'Waiting for the printer'
};

function emptyAddress(): ShippingAddress {
	return {
		name: '',
		street1: '',
		street2: '',
		city: '',
		state_code: '',
		country_code: '',
		postcode: '',
		phone_number: '',
		email: ''
	};
}

function savedAddress(): ShippingAddress {
	try {
		const raw = localStorage.getItem(ADDRESS_KEY);
		if (raw) return { ...emptyAddress(), ...(JSON.parse(raw) as Partial<ShippingAddress>) };
	} catch {
		/* a broken saved address is ignored */
	}
	return emptyAddress();
}

/**
 * Ordering printed copies of a project: the format, a cover drawn from a
 * theme, the delivery address, a live price, then Stripe Checkout.
 */
export class PrintOrderDraft {
	open = $state(false);
	step = $state<PrintStep>('book');
	catalog = $state.raw<PrintCatalog | null>(null);
	options = $state<PrintOptions>({
		binding: 'paperback',
		trim: 'a4',
		ink: 'bw',
		paper: 'uncoated',
		finish: 'matte',
		quantity: 1,
		shipping: 'MAIL',
		cover: { theme: 'midnight', title: '', subtitle: '', author: '', image: null, layout: 'full' }
	});
	address = $state<ShippingAddress>(emptyAddress());
	quote = $state.raw<PrintQuote | null>(null);
	quoteError = $state<string | null>(null);
	quoting = $state(false);
	cover = $state.raw<CoverPreview | null>(null);
	coverError = $state<string | null>(null);
	drawing = $state(false);
	ordering = $state(false);
	/** A picture is being uploaded or generated for the cover. */
	picturing = $state<null | 'upload' | 'generate' | 'reference'>(null);
	pictureError = $state<string | null>(null);
	private pictureAbort: AbortController | null = null;
	/** Project pictures the next generated picture should follow. */
	references = $state<string[]>([]);
	// A plain cache of URL lookups; nothing renders from it directly.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	private pictureUrls = new Map<string, Promise<string | null>>();
	error = $state<string | null>(null);
	private quoteSeq = 0;
	private coverSeq = 0;
	private timer: ReturnType<typeof setTimeout> | null = null;

	constructor(
		private readonly projectId: string,
		private readonly defaults: () => { title: string; author: string; email: string },
		private readonly workspace: () => Workspace | null = () => null
	) {}

	/** PNG and JPEG files of the project, by path. */
	get pictures(): string[] {
		const ws = this.workspace();
		if (!ws) return [];
		return ws.files
			.filter((f) => f.kind === 'file' && COVER_IMAGE.test(f.name))
			.map((f) => ws.pathOf(f.id))
			.filter((p): p is string => !!p)
			.sort();
	}

	/** PNG, JPEG and WebP files of the project, usable as references. */
	get referencePictures(): string[] {
		const ws = this.workspace();
		if (!ws) return [];
		return ws.files
			.filter((f) => f.kind === 'file' && REFERENCE_IMAGE.test(f.name))
			.map((f) => ws.pathOf(f.id))
			.filter((p): p is string => !!p && !this.references.includes(p))
			.sort();
	}

	/** A short-lived URL to show a project picture, or null. */
	pictureUrl(path: string): Promise<string | null> {
		const ws = this.workspace();
		const entry = ws?.files.find((f) => ws.pathOf(f.id) === path);
		if (!entry) return Promise.resolve(null);
		const key = `${entry.id}:${entry.size}`;
		let url = this.pictureUrls.get(key);
		if (!url) {
			url = session.api
				.GET('/api/v1/projects/{id}/files/{entry}/content', {
					params: { path: { id: this.projectId, entry: entry.id } }
				})
				.then(({ data }) => (data && data.kind === 'file' ? data.url : null))
				.catch(() => null);
			this.pictureUrls.set(key, url);
		}
		return url;
	}

	addReference(path: string) {
		if (!this.references.includes(path) && this.references.length < MAX_REFERENCES) {
			this.references.push(path);
		}
	}

	removeReference(path: string) {
		this.references = this.references.filter((p) => p !== path);
	}

	/** Uploads a reference picture into the project, then adds it. */
	async uploadReference(file: File) {
		const ws = this.workspace();
		if (!ws) return;
		if (!REFERENCE_IMAGE.test(file.name)) {
			this.pictureError = 'Choose a PNG, JPEG or WebP picture.';
			return;
		}
		if (file.size > MAX_REFERENCE_BYTES) {
			this.pictureError = 'A reference picture must be 10 MB or less.';
			return;
		}
		this.picturing = 'reference';
		this.pictureError = null;
		try {
			await ws.upload([file], null);
			const entry = ws.files.find((f) => f.parent_id == null && f.name === file.name);
			if (!entry) throw new Error('the picture did not arrive; try again');
			this.addReference(ws.pathOf(entry.id) ?? file.name);
		} catch (e) {
			this.pictureError = message(e);
		} finally {
			this.picturing = null;
		}
	}

	/** Puts a project picture on the cover (or none) and redraws it. */
	usePicture(path: string | null) {
		this.options.cover.image = path;
		this.pictureError = null;
		void this.drawCover();
	}

	/** Uploads a picture into the project, then uses it. */
	async uploadPicture(file: File) {
		const ws = this.workspace();
		if (!ws) return;
		if (!COVER_IMAGE.test(file.name)) {
			this.pictureError = 'Choose a PNG or JPEG picture.';
			return;
		}
		if (file.size > MAX_COVER_BYTES) {
			this.pictureError = 'The picture is larger than 50 MB.';
			return;
		}
		this.picturing = 'upload';
		this.pictureError = null;
		try {
			await ws.upload([file], null);
			const entry = ws.files.find((f) => f.parent_id == null && f.name === file.name);
			if (!entry) throw new Error('the picture did not arrive; try again');
			this.usePicture(ws.pathOf(entry.id) ?? file.name);
		} catch (e) {
			this.pictureError = message(e);
		} finally {
			this.picturing = null;
		}
	}

	/** Generates a picture for the front with AI (saved in images/), then uses it. */
	async generatePicture(prompt: string) {
		const ws = this.workspace();
		if (!ws || !prompt.trim()) return;
		this.pictureAbort?.abort();
		const abort = new AbortController();
		this.pictureAbort = abort;
		this.picturing = 'generate';
		this.pictureError = null;
		const trim = this.catalog?.trims.find((t) => t.id === this.options.trim);
		const ratio = trim ? trim.width / trim.height : 0.7;
		let path: string | null = null;
		try {
			await session.stream(
				`/api/v1/projects/${this.projectId}/ai/image`,
				{
					prompt: prompt.trim(),
					aspect_ratio: ratio < 0.71 ? '2:3' : '3:4',
					references: $state.snapshot(this.references)
				},
				(event) => {
					const data = JSON.parse(event.data) as { path?: string; message?: string };
					if (event.event === 'done') path = data.path ?? null;
					else if (event.event === 'error') this.pictureError = data.message ?? 'the AI stopped';
				},
				abort.signal
			);
			if (path) {
				await ws.refreshFiles();
				this.usePicture(path);
			}
		} catch (e) {
			if (!abort.signal.aborted) this.pictureError = message(e);
		} finally {
			if (this.pictureAbort === abort) {
				this.picturing = null;
				this.pictureAbort = null;
			}
		}
	}

	async show() {
		this.error = null;
		this.step = 'book';
		const d = this.defaults();
		if (!this.options.cover.title) this.options.cover.title = d.title;
		if (!this.options.cover.author) this.options.cover.author = d.author;
		const address = savedAddress();
		if (!address.email) address.email = d.email;
		if (!address.name) address.name = d.author;
		this.address = address;
		this.open = true;
		if (!this.catalog) {
			try {
				const { data } = await session.api.GET('/api/v1/print/catalog');
				this.catalog = data ?? null;
			} catch (e) {
				this.error = message(e);
			}
		}
		this.requote();
	}

	get binding() {
		return this.catalog?.bindings.find((b) => b.id === this.options.binding) ?? null;
	}

	/** Everything the printer needs to know where to send it. */
	get addressReady() {
		const a = this.address;
		return !!(
			a.name.trim() &&
			a.street1.trim() &&
			a.city.trim() &&
			/^[A-Za-z]{2}$/.test(a.country_code.trim()) &&
			a.postcode.trim() &&
			a.phone_number.trim() &&
			/.+@.+\..+/.test(a.email.trim())
		);
	}

	private body() {
		const a = this.address;
		const blank = (v: string | null | undefined) => (v && v.trim() ? v.trim() : null);
		return {
			options: $state.snapshot(this.options),
			address: {
				name: a.name.trim(),
				street1: a.street1.trim(),
				street2: blank(a.street2),
				city: a.city.trim(),
				state_code: blank(a.state_code),
				country_code: a.country_code.trim().toUpperCase(),
				postcode: a.postcode.trim(),
				phone_number: a.phone_number.trim(),
				email: a.email.trim()
			}
		};
	}

	/** Prices again shortly after a change (needs an address). */
	requote() {
		if (this.timer) clearTimeout(this.timer);
		if (!this.addressReady) {
			this.quote = null;
			this.quoteError = null;
			return;
		}
		this.timer = setTimeout(() => void this.fetchQuote(), 350);
	}

	private async fetchQuote() {
		const seq = ++this.quoteSeq;
		this.quoting = true;
		this.quoteError = null;
		try {
			const { data } = await session.api.POST('/api/v1/projects/{id}/print/quote', {
				params: { path: { id: this.projectId } },
				body: this.body()
			});
			if (seq === this.quoteSeq) this.quote = data ?? null;
		} catch (e) {
			if (seq === this.quoteSeq) {
				this.quote = null;
				this.quoteError = message(e);
			}
		} finally {
			if (seq === this.quoteSeq) this.quoting = false;
		}
	}

	/** Draws the cover for the current choices. */
	async drawCover() {
		const seq = ++this.coverSeq;
		this.drawing = true;
		this.coverError = null;
		try {
			const { data } = await session.api.POST('/api/v1/projects/{id}/print/cover', {
				params: { path: { id: this.projectId } },
				body: { options: $state.snapshot(this.options) }
			});
			if (seq === this.coverSeq) this.cover = data ?? null;
		} catch (e) {
			if (seq === this.coverSeq) this.coverError = message(e);
		} finally {
			if (seq === this.coverSeq) this.drawing = false;
		}
	}

	/** Creates the order and goes to Stripe to pay. */
	async pay() {
		if (!this.addressReady) {
			this.error = 'Fill in the delivery address first.';
			return;
		}
		this.ordering = true;
		this.error = null;
		try {
			const body = this.body();
			localStorage.setItem(ADDRESS_KEY, JSON.stringify(body.address));
			const { data } = await session.api.POST('/api/v1/projects/{id}/print/orders', {
				params: { path: { id: this.projectId } },
				body
			});
			if (data?.checkout_url) {
				window.location.assign(data.checkout_url);
				return;
			}
			this.error = 'Payment could not be started; try again.';
		} catch (e) {
			this.error = message(e);
		}
		this.ordering = false;
	}
}
