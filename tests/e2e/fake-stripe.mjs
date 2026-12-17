// A small fake of Stripe for tests: Checkout sessions with a hosted
// payment page, session expiry, refunds, and signed webhooks
// (`Stripe-Signature: t=…,v1=…`) sent to FAKE_STRIPE_WEBHOOK_URL.
//
// Subscriptions too: Checkout in subscription mode, a Customer Portal page
// (cancel, fail a payment, pay, end), seat changes, and the
// customer.subscription.* and invoice.* events.
//
// Test helpers: POST /_test/reset, GET /_test/sessions, GET /_test/refunds,
// GET /_test/subscriptions, POST /_test/subscriptions/<id>/<cancel|fail|pay|end>.

import { createServer } from 'node:http';
import { createHmac, randomBytes } from 'node:crypto';

const port = Number(process.env.FAKE_STRIPE_PORT ?? 4499);
const secretKey = process.env.FAKE_STRIPE_SECRET_KEY ?? 'sk_test_e2e';
const webhookSecret = process.env.FAKE_STRIPE_WEBHOOK_SECRET ?? 'whsec_e2e';
const webhookUrl = process.env.FAKE_STRIPE_WEBHOOK_URL ?? '';
const base = `http://127.0.0.1:${port}`;

let sessions, refunds, subscriptions, portals;
function reset() {
	sessions = new Map();
	refunds = [];
	subscriptions = new Map();
	portals = new Map();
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

async function send_event(type, object) {
	if (!webhookUrl) return;
	const payload = JSON.stringify({ id: id('evt'), type, data: { object } });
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
	return rest;
}

/** Applies a portal or test action to a subscription and sends its events. */
async function act(sub, action) {
	if (action === 'cancel') {
		sub.cancel_at_period_end = true;
		await send_event('customer.subscription.updated', subscriptionObject(sub));
	} else if (action === 'resume') {
		sub.cancel_at_period_end = false;
		await send_event('customer.subscription.updated', subscriptionObject(sub));
	} else if (action === 'fail') {
		sub.status = 'past_due';
		await send_event('invoice.payment_failed', {
			id: id('in'),
			object: 'invoice',
			subscription: sub.id,
			customer: sub.customer
		});
		await send_event('customer.subscription.updated', subscriptionObject(sub));
	} else if (action === 'pay') {
		sub.status = 'active';
		await send_event('invoice.paid', {
			id: id('in'),
			object: 'invoice',
			subscription: sub.id,
			customer: sub.customer
		});
		await send_event('customer.subscription.updated', subscriptionObject(sub));
	} else if (action === 'end') {
		sub.status = 'canceled';
		await send_event('customer.subscription.deleted', subscriptionObject(sub));
	} else {
		throw new Error(`unknown action ${action}`);
	}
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
				if (req.method === 'POST') {
					const f = parseForm(body);
					if (f['items[0][quantity]']) {
						sub.items.data[0].quantity = Number(f['items[0][quantity]']);
						await send_event('customer.subscription.updated', subscriptionObject(sub));
					}
				}
				return send(res, 200, subscriptionObject(sub));
			}
			if (req.method === 'POST' && url.pathname === '/v1/refunds') {
				const f = parseForm(body);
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
				const sub = {
					id: id('sub'),
					object: 'subscription',
					customer,
					status: 'active',
					cancel_at_period_end: false,
					plan_name: s.name,
					metadata: s.subscription_metadata,
					items: {
						data: [
							{
								id: id('si'),
								quantity: s.quantity,
								current_period_end:
									now() + (s.interval === 'year' ? 365 : 30) * DAY,
								price: {
									id: s.price_id ?? id('price'),
									unit_amount: s.amount_total,
									recurring: { interval: s.interval }
								}
							}
						]
					}
				};
				subscriptions.set(sub.id, sub);
				s.subscription = sub.id;
				s.customer = customer;
				await send_event('customer.subscription.created', subscriptionObject(sub));
				await send_event('invoice.paid', {
					id: id('in'),
					object: 'invoice',
					subscription: sub.id,
					customer
				});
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
		m = url.pathname.match(/^\/_test\/subscriptions\/([^/]+)\/(\w+)$/);
		if (req.method === 'POST' && m) {
			const sub = subscriptions.get(m[1]);
			if (!sub) return send(res, 404, { error: { message: 'No such subscription' } });
			await act(sub, m[2]);
			return send(res, 200, subscriptionObject(sub));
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
