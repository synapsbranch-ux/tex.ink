// A small fake of Stripe for tests: Checkout sessions with a hosted
// payment page, session expiry, refunds, and signed webhooks
// (`Stripe-Signature: t=…,v1=…`) sent to FAKE_STRIPE_WEBHOOK_URL.
//
// Subscriptions too: Checkout in subscription mode, a Customer Portal page
// (cancel, fail a payment, pay, end), seat changes, and the
// customer.subscription.* and invoice.* events.
//
// Finance too: customers, invoices with amounts, charges (with card, fee
// and balance transaction), refunds by charge (partial), disputes, payouts,
// subscription updates (plan, seats, cancel, trial, coupon, pause), list
// endpoints with pagination, and the event log (`GET /v1/events`).
//
// Test helpers: POST /_test/reset, GET /_test/sessions, GET /_test/refunds,
// GET /_test/subscriptions, POST /_test/subscriptions/<id>/<cancel|fail|pay|end>,
// POST /_test/charges/<id>/dispute, POST /_test/payouts, POST /_test/webhooks/<on|off>,
// POST /_test/seed (a few months of customers for screenshots).

import { createServer } from 'node:http';
import { createHmac, randomBytes } from 'node:crypto';

const port = Number(process.env.FAKE_STRIPE_PORT ?? 4499);
const secretKey = process.env.FAKE_STRIPE_SECRET_KEY ?? 'sk_test_e2e';
const webhookSecret = process.env.FAKE_STRIPE_WEBHOOK_SECRET ?? 'whsec_e2e';
const webhookUrl = process.env.FAKE_STRIPE_WEBHOOK_URL ?? '';
const base = `http://127.0.0.1:${port}`;

let sessions, refunds, subscriptions, portals;
let customers, invoices, charges, disputes, payouts, events, balanceTxns, webhooksOn;
function reset() {
	sessions = new Map();
	refunds = [];
	subscriptions = new Map();
	portals = new Map();
	customers = new Map();
	invoices = new Map();
	charges = new Map();
	disputes = new Map();
	payouts = new Map();
	events = [];
	balanceTxns = new Map();
	webhooksOn = true;
}
reset();

const id = (prefix) => `${prefix}_test_${randomBytes(8).toString('hex')}`;

function send(res, status, body, headers = {}) {
	const html = typeof body === 'string';
	res.writeHead(status, {
		'content-type': html ? 'text/html; charset=utf-8' : 'application/json',
		...headers
	});
	res.end(body === undefined ? '' : html ? body : JSON.stringify(body));
}

function authorized(req) {
	const auth = req.headers.authorization ?? '';
	const decoded = Buffer.from(auth.replace(/^Basic /, ''), 'base64').toString();
	return decoded === `${secretKey}:`;
}

function parseForm(body) {
	const out = {};
	for (const [k, v] of new URLSearchParams(body)) out[k] = v;
	return out;
}

async function webhook(type, session) {
	return send_event(type, {
		id: session.id,
		object: 'checkout.session',
		mode: session.mode,
		payment_status: session.payment_status,
		payment_intent: session.payment_intent,
		subscription: session.subscription ?? null,
		client_reference_id: session.client_reference_id,
		amount_total: session.amount_total,
		currency: session.currency,
		metadata: session.metadata
	});
}

let clock = 0;
async function send_event(type, object, created) {
	// Strictly increasing times keep the event order for `created[gt]`;
	// backdated events (test history) keep their own time.
	let at = created;
	if (at === undefined) {
		clock = Math.max(clock + 1, Math.floor(Date.now() / 1000));
		at = clock;
	}
	const event = {
		id: id('evt'),
		object: 'event',
		type,
		created: at,
		data: { object: structuredClone(object) }
	};
	events.push(event);
	if (!webhookUrl || !webhooksOn) return;
	const payload = JSON.stringify(event);
	const t = Math.floor(Date.now() / 1000);
	const v1 = createHmac('sha256', webhookSecret).update(`${t}.${payload}`).digest('hex');
	const res = await fetch(webhookUrl, {
		method: 'POST',
		headers: { 'content-type': 'application/json', 'stripe-signature': `t=${t},v1=${v1}` },
		body: payload
	});
	if (!res.ok) console.error('webhook answered', res.status);
}

const DAY = 86400;
const now = () => Math.floor(Date.now() / 1000);

function subscriptionObject(sub) {
	const rest = { ...sub };
	delete rest.idempotency;
	delete rest.fail_retries;
	return rest;
}

function itemAmount(sub) {
	const item = sub.items.data[0];
	let amount = item.price.unit_amount * item.quantity;
	const coupon = sub.discounts?.[0]?.coupon;
	if (coupon?.percent_off) amount = Math.round((amount * (100 - coupon.percent_off)) / 100);
	return amount;
}

/** A balance transaction for a charge: Stripe's usual 2.9% + 30. */
function balanceFor(amount, currency) {
	const fee = Math.round(amount * 0.029) + 30;
	const bt = {
		id: id('txn'),
		object: 'balance_transaction',
		amount,
		fee,
		net: amount - fee,
		currency
	};
	balanceTxns.set(bt.id, bt);
	return bt.id;
}

function newCharge(customer, amount, currency, ok, description, at) {
	const c = {
		id: id('ch'),
		object: 'charge',
		customer,
		amount,
		amount_refunded: 0,
		currency,
		status: ok ? 'succeeded' : 'failed',
		paid: ok,
		description,
		failure_code: ok ? null : 'card_declined',
		failure_message: ok ? null : 'Your card was declined.',
		payment_intent: id('pi'),
		balance_transaction: ok ? balanceFor(amount, currency) : null,
		payment_method_details: {
			card: {
				brand: 'visa',
				last4: ok ? '4242' : '0341',
				country: customers.get(customer)?.address?.country ?? 'FR'
			}
		},
		disputed: false,
		refunds: { data: [] },
		created: at ?? now()
	};
	charges.set(c.id, c);
	return c;
}

/** Bills one period of a subscription: an invoice and its charge. */
async function bill(sub, ok, reason = 'subscription_cycle', at) {
	const t = at ?? now();
	const amount = itemAmount(sub);
	const currency = sub.currency;
	const charge = newCharge(
		sub.customer,
		amount,
		currency,
		ok,
		`Subscription ${sub.plan_name}`,
		t
	);
	const inv = {
		id: id('in'),
		object: 'invoice',
		customer: sub.customer,
		subscription: sub.id,
		number: `TEX-${String(invoices.size + 1).padStart(4, '0')}`,
		status: ok ? 'paid' : 'open',
		billing_reason: reason,
		currency,
		subtotal: amount,
		tax: 0,
		total: amount,
		amount_due: amount,
		amount_paid: ok ? amount : 0,
		amount_remaining: ok ? 0 : amount,
		attempt_count: 1,
		next_payment_attempt: ok ? null : t + 3 * DAY,
		hosted_invoice_url: `${base}/invoice/${invoices.size + 1}`,
		invoice_pdf: null,
		period_start: t,
		period_end: t + (sub.items.data[0].price.recurring.interval === 'year' ? 365 : 30) * DAY,
		created: t,
		status_transitions: { paid_at: ok ? t : null }
	};
	charge.invoice = inv.id;
	invoices.set(inv.id, inv);
	if (amount > 0) await send_event(ok ? 'charge.succeeded' : 'charge.failed', charge, at);
	await send_event(ok ? 'invoice.paid' : 'invoice.payment_failed', inv, at);
	return inv;
}

/** Pays an open invoice: a new successful charge. */
async function payInvoice(inv, at) {
	const t = at ?? now();
	const charge = newCharge(
		inv.customer,
		inv.amount_remaining,
		inv.currency,
		true,
		'Invoice payment',
		t
	);
	charge.invoice = inv.id;
	inv.status = 'paid';
	inv.amount_paid = inv.amount_due;
	inv.amount_remaining = 0;
	inv.attempt_count += 1;
	inv.next_payment_attempt = null;
	inv.status_transitions = { paid_at: t };
	await send_event('charge.succeeded', charge, at);
	await send_event('invoice.paid', inv, at);
}

/** Applies a portal or test action to a subscription and sends its events. */
async function act(sub, action, at) {
	const t = at ?? now();
	if (action === 'cancel') {
		sub.cancel_at_period_end = true;
		sub.canceled_at = t;
		sub.cancellation_details = { reason: 'cancellation_requested', feedback: 'too_expensive' };
		await send_event('customer.subscription.updated', subscriptionObject(sub), at);
	} else if (action === 'resume') {
		sub.cancel_at_period_end = false;
		sub.canceled_at = null;
		await send_event('customer.subscription.updated', subscriptionObject(sub), at);
	} else if (action === 'fail') {
		sub.status = 'past_due';
		await bill(sub, false, 'subscription_cycle', at);
		await send_event('customer.subscription.updated', subscriptionObject(sub), at);
	} else if (action === 'pay') {
		sub.status = 'active';
		const open = [...invoices.values()].find(
			(i) => i.subscription === sub.id && i.status === 'open'
		);
		if (open) await payInvoice(open, at);
		else await bill(sub, true, 'subscription_cycle', at);
		await send_event('customer.subscription.updated', subscriptionObject(sub), at);
	} else if (action === 'end') {
		sub.status = 'canceled';
		sub.ended_at = t;
		sub.canceled_at = sub.canceled_at ?? t;
		for (const inv of invoices.values())
			if (inv.subscription === sub.id && inv.status === 'open') {
				inv.status = 'void';
				await send_event('invoice.voided', inv, at);
			}
		await send_event('customer.subscription.deleted', subscriptionObject(sub), at);
	} else {
		throw new Error(`unknown action ${action}`);
	}
}

function ensureCustomer(customerId, email, country = 'FR', at) {
	if (customers.has(customerId)) return null;
	const c = {
		id: customerId,
		object: 'customer',
		email: email ?? null,
		name: null,
		address: { country },
		delinquent: false,
		created: at ?? now(),
		metadata: {}
	};
	customers.set(c.id, c);
	return c;
}

/** Creates an active subscription (as Checkout does) and bills it. */
async function subscribe({
	customer,
	email,
	name,
	amount,
	currency,
	interval,
	quantity,
	price,
	metadata,
	trialDays,
	country,
	at
}) {
	const t = at ?? now();
	const created = ensureCustomer(customer, email, country, t);
	if (created) await send_event('customer.created', created, at);
	const sub = {
		id: id('sub'),
		object: 'subscription',
		customer,
		currency,
		status: trialDays ? 'trialing' : 'active',
		cancel_at_period_end: false,
		created: t,
		start_date: t,
		trial_end: trialDays ? t + trialDays * DAY : null,
		canceled_at: null,
		ended_at: null,
		pause_collection: null,
		discounts: [],
		plan_name: name,
		metadata: metadata ?? {},
		items: {
			data: [
				{
					id: id('si'),
					quantity,
					current_period_end: t + (interval === 'year' ? 365 : 30) * DAY,
					price: {
						id: price ?? id('price'),
						product: `prod_${(name ?? 'plan').toLowerCase().replace(/\W+/g, '_')}`,
						unit_amount: amount,
						currency,
						recurring: { interval, interval_count: 1 }
					}
				}
			]
		}
	};
	subscriptions.set(sub.id, sub);
	await send_event('customer.subscription.created', subscriptionObject(sub), at);
	if (!trialDays) await bill(sub, true, 'subscription_create', at);
	return sub;
}

/** Seeded random numbers, so the demo history is the same every run. */
function rng(seed) {
	let x = seed >>> 0 || 1;
	return () => {
		x ^= x << 13;
		x ^= x >>> 17;
		x ^= x << 5;
		return (x >>> 0) / 4294967296;
	};
}

const SEED_PLANS = [
	{ name: 'Pro', plan: 'pro', amount: 3000, interval: 'month', weight: 45 },
	{ name: 'Pro (annual)', plan: 'pro', amount: 28800, interval: 'year', weight: 15 },
	{ name: 'Max', plan: 'max', amount: 5500, interval: 'month', weight: 22 },
	{ name: 'Max (annual)', plan: 'max', amount: 52800, interval: 'year', weight: 6 },
	{ name: 'Team', plan: 'team', amount: 10000, interval: 'month', weight: 12, seats: true }
];
const SEED_COUNTRIES = [
	'FR',
	'FR',
	'FR',
	'DE',
	'US',
	'US',
	'GB',
	'CA',
	'ES',
	'IT',
	'NL',
	'CH',
	'BE'
];

/**
 * A few months of made-up customers for screenshots: sign-ups that grow,
 * renewals, trials, churn, a failed payment, a refund and a dispute. Events
 * are recorded with their past dates but not sent: the server imports them
 * with a full sync. `workspaces` ([{ id, email, plan }]) become paying
 * customers too, so their admin pages have a billing history.
 */
async function seedHistory({ months = 9, workspaces = [], seed = 7 } = {}) {
	const random = rng(seed);
	const pick = (list) => list[Math.floor(random() * list.length)];
	const was = webhooksOn;
	webhooksOn = false;
	const end = now();
	const start = end - months * 30 * DAY;
	const plan = () => {
		let r = random() * 100;
		for (const p of SEED_PLANS) if ((r -= p.weight) <= 0) return p;
		return SEED_PLANS[0];
	};
	const people = [];
	for (let m = 0; m < months; m++) {
		const count = 3 + Math.round(m * 1.6 + random() * 3);
		for (let i = 0; i < count; i++) {
			const at = Math.floor(start + (m + random()) * 30 * DAY);
			if (at > end - DAY) continue;
			people.push({ at, plan: plan() });
		}
	}
	for (const [i, w] of workspaces.entries()) {
		const p = SEED_PLANS.find((x) => x.plan === (w.plan ?? 'pro')) ?? SEED_PLANS[0];
		people.push({ at: start + (i + 1) * 20 * DAY, plan: p, workspace: w, loyal: true });
	}
	people.sort((a, b) => a.at - b.at);
	let n = 0;
	const live = [];
	for (const person of people) {
		n += 1;
		const p = person.plan;
		const trial = !person.loyal && random() < 0.2 ? 14 : 0;
		const seats = p.seats ? 3 + Math.floor(random() * 6) : 1;
		const sub = await subscribe({
			customer: id('cus'),
			email:
				person.workspace?.email ??
				`${pick(['lab', 'team', 'phd', 'prof', 'ra'])}${n}@${pick(['univ-lyon', 'ethz', 'tum', 'ucl', 'mcgill', 'upsaclay', 'uva', 'unibo'])}.demo`,
			name: p.name,
			amount: p.amount,
			currency: 'usd',
			interval: p.interval,
			quantity: seats,
			metadata: {
				texink_plan: p.plan,
				...(person.workspace
					? { texink_kind: 'subscription', texink_workspace: person.workspace.id }
					: {})
			},
			trialDays: trial,
			country: pick(SEED_COUNTRIES),
			at: person.at
		});
		const period = (p.interval === 'year' ? 365 : 30) * DAY;
		let t = person.at;
		if (trial) {
			t += trial * DAY;
			if (t > end) {
				live.push(sub);
				continue;
			}
			if (random() < 0.35) {
				await act(sub, 'end', t);
				continue;
			}
			sub.status = 'active';
			await bill(sub, true, 'subscription_cycle', t);
			await send_event('customer.subscription.updated', subscriptionObject(sub), t);
		}
		// Monthly churn of about 4%, a bit more for monthly plans.
		const churn = person.loyal ? 0 : p.interval === 'year' ? 0.15 : 0.06;
		let ended = false;
		for (t += period; t < end; t += period) {
			if (random() < churn) {
				sub.canceled_at = t - 10 * DAY;
				sub.cancellation_details = {
					reason: 'cancellation_requested',
					feedback: pick([
						'too_expensive',
						'unused',
						'switched_service',
						'missing_features'
					])
				};
				await act(sub, 'end', t);
				ended = true;
				break;
			}
			// Now and then a card fails once and is paid on the retry.
			if (random() < 0.04) {
				const inv = await bill(sub, false, 'subscription_cycle', t);
				await payInvoice(inv, t + 3 * DAY);
			} else {
				await bill(sub, true, 'subscription_cycle', t);
			}
			sub.items.data[0].current_period_end = t + period;
		}
		if (!ended) {
			sub.items.data[0].current_period_end = t;
			live.push(sub);
		}
	}
	// Recent events: one failed renewal still open, a cancel at period end,
	// a refund and a dispute on paid charges, and two payouts.
	const monthly = live.filter(
		(s) => s.items.data[0].price.recurring.interval === 'month' && !s.metadata.texink_workspace
	);
	if (monthly[0]) {
		monthly[0].status = 'past_due';
		await bill(monthly[0], false, 'subscription_cycle', end - 2 * DAY);
		await send_event(
			'customer.subscription.updated',
			subscriptionObject(monthly[0]),
			end - 2 * DAY
		);
	}
	if (monthly[1]) await act(monthly[1], 'cancel', end - 3 * DAY);
	const paid = [...charges.values()].filter((c) => c.status === 'succeeded');
	const recent = paid.filter((c) => c.created > end - 25 * DAY);
	if (recent[0]) {
		const c = recent[0];
		const r = {
			id: id('re'),
			object: 'refund',
			charge: c.id,
			payment_intent: c.payment_intent,
			amount: c.amount,
			currency: c.currency,
			reason: 'requested_by_customer',
			status: 'succeeded',
			created: end - 4 * DAY
		};
		refunds.push(r);
		c.amount_refunded = c.amount;
		c.refunds.data.push(r);
		await send_event('refund.created', r, r.created);
	}
	if (recent[1]) {
		const c = recent[1];
		const d = {
			id: id('dp'),
			object: 'dispute',
			charge: c.id,
			amount: c.amount,
			currency: c.currency,
			status: 'needs_response',
			reason: 'fraudulent',
			evidence_details: { due_by: end + 6 * DAY },
			created: end - DAY
		};
		disputes.set(d.id, d);
		c.disputed = true;
		await send_event('charge.dispute.created', d, d.created);
	}
	for (const days of [9, 2]) {
		const p = {
			id: id('po'),
			object: 'payout',
			amount: 180000 + Math.floor(random() * 90000),
			currency: 'usd',
			status: 'paid',
			arrival_date: end - days * DAY + 2 * DAY,
			created: end - days * DAY
		};
		payouts.set(p.id, p);
		await send_event('payout.paid', p, p.created);
	}
	webhooksOn = was;
	return { customers: customers.size, subscriptions: subscriptions.size, live: live.length };
}

function portalPage(portal) {
	const subs = [...subscriptions.values()].filter((s) => s.customer === portal.customer);
	const rows = subs
		.map((s) => {
			const item = s.items.data[0];
			const ends = new Date(item.current_period_end * 1000).toDateString();
			const state =
				s.status === 'canceled'
					? 'Ended'
					: s.cancel_at_period_end
						? `Cancels on ${ends}`
						: s.status === 'past_due'
							? 'Payment failed'
							: `Renews on ${ends}`;
			const buttons =
				s.status === 'canceled'
					? ''
					: ['cancel', 'resume', 'fail', 'pay', 'end']
							.map(
								(a) =>
									`<button name="action" value="${a}">${{ cancel: 'Cancel plan', resume: 'Keep plan', fail: 'Simulate a failed payment', pay: 'Pay now', end: 'End now' }[a]}</button>`
							)
							.join('');
			return `<section><h2>${esc(s.plan_name)}</h2><p>${esc(state)}</p><form method="post" action="/portal/${portal.id}/${s.id}">${buttons}</form></section>`;
		})
		.join('');
	return `<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1"><title>Billing · Test portal</title>
<style>body{font-family:system-ui,sans-serif;background:#f6f8fa;margin:0;display:grid;place-items:center;min-height:100vh}
main{background:#fff;border:1px solid #e3e8ee;border-radius:12px;padding:32px;width:min(480px,90vw)}h1{font-size:20px;margin:0 0 16px}h2{font-size:16px;margin:0}
section{border-top:1px solid #e3e8ee;padding:16px 0}button{margin:4px 6px 0 0;background:#fff;border:1px solid #d1d5db;border-radius:6px;padding:6px 10px;cursor:pointer}
.test{display:inline-block;background:#fff4e5;color:#b45309;font-size:12px;border-radius:6px;padding:2px 8px;margin-bottom:12px}a{color:#635bff}</style></head>
<body><main><span class="test">Test mode</span><h1>Manage your plan</h1>${rows || '<p>No subscriptions.</p>'}<a href="${esc(portal.return_url)}">Return to TexInk</a></main></body></html>`;
}

const money = (cents, currency) =>
	new Intl.NumberFormat('en-US', { style: 'currency', currency: currency.toUpperCase() }).format(
		cents / 100
	);

const esc = (t) => String(t ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function payPage(s) {
	return `<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1"><title>Pay · Test checkout</title>
<style>body{font-family:system-ui,sans-serif;background:#f6f8fa;margin:0;display:grid;place-items:center;min-height:100vh}
main{background:#fff;border:1px solid #e3e8ee;border-radius:12px;padding:32px;width:min(420px,90vw);box-shadow:0 8px 24px rgba(0,0,0,.06)}
h1{font-size:15px;color:#6b7280;font-weight:500;margin:0 0 4px}.amount{font-size:32px;font-weight:700;margin:0 0 16px}
p{color:#374151;font-size:14px}.test{display:inline-block;background:#fff4e5;color:#b45309;font-size:12px;border-radius:6px;padding:2px 8px;margin-bottom:12px}
button{width:100%;background:#635bff;color:#fff;border:0;border-radius:8px;padding:12px;font-size:16px;font-weight:600;cursor:pointer}a{display:block;text-align:center;margin-top:12px;color:#6b7280;font-size:13px}</style></head>
<body><main><span class="test">Test mode</span><h1>${esc(s.name)}</h1><p class="amount">${money(s.amount_total, s.currency)}${s.mode === 'subscription' ? `<small style="font-size:15px;color:#6b7280;font-weight:500"> / ${esc(s.interval)}</small>` : ''}</p><p>${esc(s.description)}</p>
<form method="post" action="/pay/${s.id}"><button type="submit">${s.mode === 'subscription' ? 'Subscribe' : 'Pay'}</button></form><a href="${esc(s.cancel_url)}">Cancel</a></main></body></html>`;
}

async function readBody(req) {
	const chunks = [];
	for await (const c of req) chunks.push(c);
	return Buffer.concat(chunks).toString();
}

const server = createServer(async (req, res) => {
	const url = new URL(req.url, base);
	const body = await readBody(req);
	try {
		if (url.pathname.startsWith('/v1/')) {
			if (!authorized(req)) return send(res, 401, { error: { message: 'Invalid API Key' } });
			if (req.method === 'POST' && url.pathname === '/v1/checkout/sessions') {
				const f = parseForm(body);
				const key = req.headers['idempotency-key'];
				const existing = [...sessions.values()].find((s) => key && s.idempotency === key);
				if (existing) return send(res, 200, existing);
				const metadata = {};
				for (const [k, v] of Object.entries(f)) {
					const m = k.match(/^metadata\[(.+)\]$/);
					if (m) metadata[m[1]] = v;
				}
				const s = {
					id: id('cs'),
					object: 'checkout.session',
					idempotency: key,
					mode: f.mode,
					status: 'open',
					payment_status: 'unpaid',
					payment_intent: null,
					amount_total: Number(f['line_items[0][price_data][unit_amount]'] ?? 0),
					currency: f['line_items[0][price_data][currency]'] ?? 'usd',
					name: f['line_items[0][price_data][product_data][name]'] ?? 'Subscription',
					description: f['line_items[0][price_data][product_data][description]'],
					price_id: f['line_items[0][price]'] ?? null,
					interval: f['line_items[0][price_data][recurring][interval]'] ?? 'month',
					quantity: Number(f['line_items[0][quantity]'] ?? 1),
					customer: f.customer ?? null,
					subscription_metadata: Object.fromEntries(
						Object.entries(f)
							.map(([k, v]) => [
								k.match(/^subscription_data\[metadata\]\[(.+)\]$/)?.[1],
								v
							])
							.filter(([k]) => k)
					),
					success_url: f.success_url,
					cancel_url: f.cancel_url,
					client_reference_id: f.client_reference_id,
					customer_email: f.customer_email,
					metadata
				};
				s.url = `${base}/pay/${s.id}`;
				sessions.set(s.id, s);
				return send(res, 200, s);
			}
			let m = url.pathname.match(/^\/v1\/checkout\/sessions\/([^/]+)\/expire$/);
			if (req.method === 'POST' && m) {
				const s = sessions.get(m[1]);
				if (!s || s.status !== 'open')
					return send(res, 400, { error: { message: 'Session is not open' } });
				s.status = 'expired';
				await webhook('checkout.session.expired', s);
				return send(res, 200, s);
			}
			if (req.method === 'POST' && url.pathname === '/v1/billing_portal/sessions') {
				const f = parseForm(body);
				const portal = { id: id('bps'), customer: f.customer, return_url: f.return_url };
				portal.url = `${base}/portal/${portal.id}`;
				portals.set(portal.id, portal);
				return send(res, 200, portal);
			}
			m = url.pathname.match(/^\/v1\/subscriptions\/([^/]+)$/);
			if (m) {
				const sub = subscriptions.get(m[1]);
				if (!sub) return send(res, 404, { error: { message: 'No such subscription' } });
				if (req.method === 'DELETE') {
					await act(sub, 'end');
					return send(res, 200, subscriptionObject(sub));
				}
				if (req.method === 'POST') {
					const f = parseForm(body);
					const item = sub.items.data[0];
					if (f['items[0][quantity]']) item.quantity = Number(f['items[0][quantity]']);
					if (f['items[0][price]'])
						item.price = { ...item.price, id: f['items[0][price]'] };
					if (f['items[0][price_data][unit_amount]']) {
						item.price = {
							...item.price,
							id: id('price'),
							product: f['items[0][price_data][product]'] ?? item.price.product,
							unit_amount: Number(f['items[0][price_data][unit_amount]']),
							recurring: {
								interval: f['items[0][price_data][recurring][interval]'] ?? 'month',
								interval_count: 1
							}
						};
					}
					if ('cancel_at_period_end' in f) {
						sub.cancel_at_period_end = f.cancel_at_period_end === 'true';
						sub.canceled_at = sub.cancel_at_period_end ? now() : null;
					}
					if (f.trial_end) {
						sub.trial_end = Number(f.trial_end);
						item.current_period_end = sub.trial_end;
						if (sub.status === 'active') sub.status = 'trialing';
					}
					if (f['discounts[0][coupon]']) {
						const coupon = f['discounts[0][coupon]'];
						const pct = Number(coupon.match(/(\d+)$/)?.[1] ?? 10);
						sub.discounts = [
							{
								id: id('di'),
								object: 'discount',
								coupon: { id: coupon, percent_off: pct, duration: 'forever' }
							}
						];
					}
					if (f['cancellation_details[feedback]'] || f['cancellation_details[comment]'])
						sub.cancellation_details = {
							reason: 'cancellation_requested',
							feedback: f['cancellation_details[feedback]'] ?? null,
							comment: f['cancellation_details[comment]'] ?? null
						};
					if (f['pause_collection[behavior]'])
						sub.pause_collection = {
							behavior: f['pause_collection[behavior]'],
							resumes_at: f['pause_collection[resumes_at]']
								? Number(f['pause_collection[resumes_at]'])
								: null
						};
					if ('pause_collection' in f && f.pause_collection === '')
						sub.pause_collection = null;
					for (const [k, v] of Object.entries(f)) {
						const mm = k.match(/^metadata\[(.+)\]$/);
						if (mm) sub.metadata[mm[1]] = v;
					}
					await send_event('customer.subscription.updated', subscriptionObject(sub));
				}
				return send(res, 200, subscriptionObject(sub));
			}
			m = url.pathname.match(
				/^\/v1\/(charges|invoices|balance_transactions|customers)\/([^/]+)$/
			);
			if (req.method === 'GET' && m) {
				const store = { charges, invoices, balance_transactions: balanceTxns, customers }[
					m[1]
				];
				const o = store.get(m[2]);
				if (!o) return send(res, 404, { error: { message: 'No such object' } });
				return send(res, 200, o);
			}
			m = url.pathname.match(/^\/v1\/invoices\/([^/]+)\/pay$/);
			if (req.method === 'POST' && m) {
				const inv = invoices.get(m[1]);
				if (!inv || inv.status !== 'open')
					return send(res, 400, { error: { message: 'Invoice is not open' } });
				// Cards ending in 0341 keep failing.
				const sub = subscriptions.get(inv.subscription);
				if (sub && sub.fail_retries) {
					inv.attempt_count += 1;
					return send(res, 402, { error: { message: 'Your card was declined.' } });
				}
				await payInvoice(inv);
				if (sub) {
					sub.status = 'active';
					await send_event('customer.subscription.updated', subscriptionObject(sub));
				}
				return send(res, 200, inv);
			}
			m = url.pathname.match(
				/^\/v1\/(customers|subscriptions|invoices|charges|refunds|disputes|payouts|events)$/
			);
			if (req.method === 'GET' && m) {
				const all = {
					customers: [...customers.values()],
					subscriptions: [...subscriptions.values()].map(subscriptionObject),
					invoices: [...invoices.values()],
					charges: [...charges.values()],
					refunds: refunds.filter((r) => r.object === 'refund'),
					disputes: [...disputes.values()],
					payouts: [...payouts.values()],
					events: events.filter((e) => {
						const gt = Number(url.searchParams.get('created[gt]') ?? 0);
						const types = url.searchParams.getAll('types[]');
						return e.created > gt && (!types.length || types.includes(e.type));
					})
				}[m[1]];
				// Newest first, as Stripe lists.
				const sorted = all.slice().sort((a, b) => (b.created ?? 0) - (a.created ?? 0));
				const limit = Number(url.searchParams.get('limit') ?? 10);
				const after = url.searchParams.get('starting_after');
				const from = after ? sorted.findIndex((o) => o.id === after) + 1 : 0;
				const data = sorted.slice(from, from + limit);
				return send(res, 200, {
					object: 'list',
					data,
					has_more: from + limit < sorted.length
				});
			}
			if (req.method === 'POST' && url.pathname === '/v1/refunds') {
				const f = parseForm(body);
				if (f.charge) {
					const charge = charges.get(f.charge);
					if (!charge) return send(res, 400, { error: { message: 'No such charge' } });
					const key = req.headers['idempotency-key'];
					const existing = refunds.find((r) => key && r.idempotency === key);
					if (existing) return send(res, 200, existing);
					const left = charge.amount - charge.amount_refunded;
					const amount = f.amount ? Number(f.amount) : left;
					if (amount <= 0 || amount > left)
						return send(res, 400, {
							error: { message: 'Refund amount is greater than the charge' }
						});
					const refund = {
						id: id('re'),
						object: 'refund',
						idempotency: key,
						charge: charge.id,
						payment_intent: charge.payment_intent,
						amount,
						currency: charge.currency,
						reason: f.reason ?? null,
						status: 'succeeded',
						created: now()
					};
					refunds.push(refund);
					charge.amount_refunded += amount;
					charge.refunds.data.push(refund);
					await send_event('refund.created', refund);
					await send_event('charge.refunded', charge);
					const { idempotency: _, ...out } = refund;
					return send(res, 200, out);
				}
				const paid = [...sessions.values()].find(
					(s) => s.payment_intent === f.payment_intent
				);
				if (!paid) return send(res, 400, { error: { message: 'No such payment_intent' } });
				const key = req.headers['idempotency-key'];
				const existing = refunds.find((r) => key && r.idempotency === key);
				if (existing) return send(res, 200, existing);
				const refund = {
					id: id('re'),
					idempotency: key,
					payment_intent: f.payment_intent,
					amount: f.amount ? Number(f.amount) : paid.amount_total,
					status: 'succeeded'
				};
				refunds.push(refund);
				return send(res, 200, refund);
			}
			return send(res, 404, { error: { message: 'Unrecognized request URL' } });
		}
		if (url.pathname === '/favicon.ico') return send(res, 204);
		let m = url.pathname.match(/^\/pay\/([^/]+)$/);
		if (m) {
			const s = sessions.get(m[1]);
			if (!s) return send(res, 404, 'No such session');
			if (req.method === 'GET') return send(res, 200, payPage(s));
			if (s.status !== 'open') return send(res, 400, 'This session is no longer open');
			s.status = 'complete';
			s.payment_status = 'paid';
			if (s.mode === 'subscription') {
				const customer = s.customer ?? id('cus');
				const sub = await subscribe({
					customer,
					email: s.customer_email,
					name: s.name,
					amount: s.amount_total,
					currency: s.currency,
					interval: s.interval,
					quantity: s.quantity,
					price: s.price_id,
					metadata: s.subscription_metadata
				});
				s.subscription = sub.id;
				s.customer = customer;
			} else {
				s.payment_intent = id('pi');
			}
			await webhook('checkout.session.completed', s);
			return send(res, 303, undefined, { location: s.success_url });
		}
		m = url.pathname.match(/^\/portal\/([^/]+)(?:\/([^/]+))?$/);
		if (m) {
			const portal = portals.get(m[1]);
			if (!portal) return send(res, 404, 'No such portal session');
			if (req.method === 'POST' && m[2]) {
				const sub = subscriptions.get(m[2]);
				if (!sub || sub.customer !== portal.customer)
					return send(res, 404, 'No such subscription');
				await act(sub, parseForm(body).action);
				return send(res, 303, undefined, { location: `/portal/${portal.id}` });
			}
			return send(res, 200, portalPage(portal));
		}
		if (url.pathname === '/_test/subscriptions')
			return send(res, 200, [...subscriptions.values()]);
		m = url.pathname.match(/^\/_test\/charges\/([^/]+)\/dispute$/);
		if (req.method === 'POST' && m) {
			const charge = charges.get(m[1]);
			if (!charge) return send(res, 404, { error: { message: 'No such charge' } });
			const d = {
				id: id('dp'),
				object: 'dispute',
				charge: charge.id,
				amount: charge.amount,
				currency: charge.currency,
				status: 'needs_response',
				reason: 'fraudulent',
				evidence_details: { due_by: now() + 7 * DAY },
				created: now()
			};
			disputes.set(d.id, d);
			charge.disputed = true;
			await send_event('charge.dispute.created', d);
			return send(res, 200, d);
		}
		if (req.method === 'POST' && url.pathname === '/_test/payouts') {
			const f = body ? JSON.parse(body) : {};
			const p = {
				id: id('po'),
				object: 'payout',
				amount: f.amount ?? 10000,
				currency: f.currency ?? 'usd',
				status: 'paid',
				arrival_date: now() + 2 * DAY,
				created: now()
			};
			payouts.set(p.id, p);
			await send_event('payout.paid', p);
			return send(res, 200, p);
		}
		m = url.pathname.match(/^\/_test\/webhooks\/(on|off)$/);
		if (req.method === 'POST' && m) {
			webhooksOn = m[1] === 'on';
			return send(res, 200, { webhooks: webhooksOn });
		}
		m = url.pathname.match(/^\/_test\/subscriptions\/([^/]+)\/fail_retries$/);
		if (req.method === 'POST' && m) {
			const sub = subscriptions.get(m[1]);
			if (!sub) return send(res, 404, { error: { message: 'No such subscription' } });
			sub.fail_retries = true;
			return send(res, 200, subscriptionObject(sub));
		}
		if (req.method === 'POST' && url.pathname === '/_test/subscribe') {
			const f = JSON.parse(body);
			const sub = await subscribe({
				quantity: 1,
				interval: 'month',
				currency: 'usd',
				...f,
				customer: f.customer ?? id('cus')
			});
			return send(res, 200, subscriptionObject(sub));
		}
		m = url.pathname.match(/^\/_test\/subscriptions\/([^/]+)\/(\w+)$/);
		if (req.method === 'POST' && m) {
			const sub = subscriptions.get(m[1]);
			if (!sub) return send(res, 404, { error: { message: 'No such subscription' } });
			await act(sub, m[2], Number(url.searchParams.get('at')) || undefined);
			return send(res, 200, subscriptionObject(sub));
		}
		if (req.method === 'POST' && url.pathname === '/_test/seed') {
			return send(res, 200, await seedHistory(body ? JSON.parse(body) : {}));
		}
		if (req.method === 'POST' && url.pathname === '/_test/reset') {
			reset();
			return send(res, 200, { ok: true });
		}
		if (url.pathname === '/_test/sessions') return send(res, 200, [...sessions.values()]);
		if (url.pathname === '/_test/refunds') return send(res, 200, refunds);
		return send(res, 404, { error: { message: 'Not found' } });
	} catch (error) {
		console.error(error);
		return send(res, 500, { error: { message: String(error) } });
	}
});

server.listen(port, '127.0.0.1', () => console.log(`fake Stripe on ${port}`));
