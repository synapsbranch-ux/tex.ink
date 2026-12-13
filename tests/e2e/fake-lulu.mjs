// A small fake of Lulu's Print API for tests: client-credentials tokens,
// cost calculations, cover dimensions, print jobs (their files are fetched
// and must be PDFs), cancelling, and signed status webhooks
// (`Lulu-HMAC-SHA256`, hex) sent to FAKE_LULU_WEBHOOK_URL.
//
// Test helpers: POST /_test/reset, GET /_test/jobs,
// POST /_test/advance {id, status} (moves a job on and sends the webhook).

import { createServer } from 'node:http';
import { createHmac, randomBytes } from 'node:crypto';

const port = Number(process.env.FAKE_LULU_PORT ?? 4500);
const clientKey = process.env.FAKE_LULU_CLIENT_KEY ?? 'e2e-lulu-key';
const clientSecret = process.env.FAKE_LULU_CLIENT_SECRET ?? 'e2e-lulu-secret';
const webhookUrl = process.env.FAKE_LULU_WEBHOOK_URL ?? '';

let tokens, jobs, nextId;
function reset() {
	tokens = new Set();
	jobs = new Map();
	// Ids stay unique across restarts, like the real service.
	nextId = 1000 + (Math.floor(Date.now() / 1000) % 1_000_000) * 100;
}
reset();

function send(res, status, body) {
	res.writeHead(status, { 'content-type': 'application/json' });
	res.end(body === undefined ? '' : JSON.stringify(body));
}

const SHIPPING = {
	MAIL: 4.99,
	PRIORITY_MAIL: 6.99,
	GROUND: 7.99,
	EXPEDITED: 14.99,
	EXPRESS: 24.99
};
const BASE = { PB: 2.5, CW: 8.0, CO: 5.0, SS: 1.5 };

function parsePod(pod) {
	const m = /^(\d{4})X(\d{4})(BW|FC)(STD|PRE)(PB|CW|CO|SS)(\d{3}[A-Z]{2}\d{3})([MG])XX$/.exec(
		pod ?? ''
	);
	if (!m) return null;
	return {
		width: Number(m[1]) / 100,
		height: Number(m[2]) / 100,
		color: m[3] === 'FC',
		binding: m[5]
	};
}

function checkAddress(a) {
	if (!a) return 'shipping_address is required';
	for (const f of ['street1', 'city', 'country_code', 'postcode', 'phone_number'])
		if (!a[f]) return `shipping_address.${f} is required`;
	if (a.country_code === 'ZZ') return 'country not served';
	return null;
}

const round = (n) => Math.round(n * 100) / 100;

function jobJson(job) {
	return {
		id: job.id,
		external_id: job.external_id,
		status: { name: job.status, messages: job.message ? { info: job.message } : {} },
		line_items: [
			{
				title: job.title,
				quantity: job.quantity,
				pod_package_id: job.pod,
				tracking_urls: job.tracking ? [job.tracking] : [],
				tracking_id: job.tracking ? 'TRK123' : null,
				carrier_name: job.tracking ? 'UPS' : null
			}
		],
		estimated_shipping_dates: { arrival_min: '2026-12-21', arrival_max: '2026-12-24' },
		shipping_address: job.address,
		shipping_level: job.shipping_level
	};
}

async function webhook(job) {
	if (!webhookUrl) return;
	const payload = JSON.stringify({ topic: 'PRINT_JOB_STATUS_CHANGED', data: jobJson(job) });
	const signature = createHmac('sha256', clientSecret).update(payload).digest('hex');
	const res = await fetch(webhookUrl, {
		method: 'POST',
		headers: { 'content-type': 'application/json', 'lulu-hmac-sha256': signature },
		body: payload
	});
	if (!res.ok) console.error('webhook answered', res.status);
}

async function isPdf(url) {
	try {
		const res = await fetch(url);
		if (!res.ok) return false;
		const buf = Buffer.from(await res.arrayBuffer());
		return buf.subarray(0, 5).toString() === '%PDF-';
	} catch {
		return false;
	}
}

async function readBody(req) {
	const chunks = [];
	for await (const c of req) chunks.push(c);
	return Buffer.concat(chunks).toString();
}

const server = createServer(async (req, res) => {
	const url = new URL(req.url, `http://127.0.0.1:${port}`);
	const raw = await readBody(req);
	const body = raw && req.headers['content-type']?.includes('json') ? JSON.parse(raw) : {};
	try {
		if (
			req.method === 'POST' &&
			url.pathname === '/auth/realms/glasstree/protocol/openid-connect/token'
		) {
			const basic = Buffer.from(
				(req.headers.authorization ?? '').replace(/^Basic /, ''),
				'base64'
			).toString();
			if (basic !== `${clientKey}:${clientSecret}`)
				return send(res, 401, { error: 'invalid_client' });
			if (new URLSearchParams(raw).get('grant_type') !== 'client_credentials')
				return send(res, 400, { error: 'unsupported_grant_type' });
			const token = randomBytes(12).toString('hex');
			tokens.add(token);
			return send(res, 200, { access_token: token, expires_in: 3600, token_type: 'Bearer' });
		}
		if (url.pathname.startsWith('/_test/')) {
			if (url.pathname === '/_test/reset') {
				reset();
				return send(res, 200, { ok: true });
			}
			if (url.pathname === '/_test/jobs') return send(res, 200, [...jobs.values()]);
			if (url.pathname === '/_test/advance') {
				const job = jobs.get(Number(body.id));
				if (!job) return send(res, 404, { detail: 'Not found.' });
				job.status = body.status;
				if (body.status === 'SHIPPED') job.tracking = 'https://track.example/TRK123';
				if (body.message) job.message = body.message;
				await webhook(job);
				return send(res, 200, jobJson(job));
			}
			return send(res, 404, {});
		}
		const bearer = (req.headers.authorization ?? '').replace(/^Bearer /, '');
		if (!tokens.has(bearer))
			return send(res, 401, { detail: 'Authentication credentials were not provided.' });

		if (req.method === 'POST' && url.pathname === '/print-job-cost-calculations/') {
			const item = body.line_items?.[0];
			const pod = parsePod(item?.pod_package_id);
			if (!pod) return send(res, 400, { line_items: ['invalid pod_package_id'] });
			const problem = checkAddress(body.shipping_address);
			if (problem) return send(res, 400, { shipping_address: [problem] });
			const ship = SHIPPING[body.shipping_option];
			if (ship === undefined) return send(res, 400, { shipping_option: ['invalid'] });
			const unit = BASE[pod.binding] + item.page_count * (pod.color ? 0.035 : 0.012);
			const items = round(unit * item.quantity);
			const tax = round((items + ship) * 0.0);
			return send(res, 200, {
				line_item_costs: [
					{
						quantity: item.quantity,
						total_cost_excl_tax: String(items),
						total_cost_incl_tax: String(items)
					}
				],
				shipping_cost: {
					total_cost_excl_tax: String(ship),
					total_cost_incl_tax: String(ship)
				},
				fulfillment_cost: { total_cost_excl_tax: '0.75', total_cost_incl_tax: '0.75' },
				total_tax: String(tax),
				total_cost_excl_tax: String(round(items + ship + 0.75)),
				total_cost_incl_tax: String(round(items + ship + 0.75 + tax)),
				currency: 'USD'
			});
		}
		if (req.method === 'POST' && url.pathname === '/cover-dimensions/') {
			const pod = parsePod(body.pod_package_id);
			if (!pod) return send(res, 400, { pod_package_id: ['invalid'] });
			const pages = Number(body.interior_page_count);
			const spine = pod.binding === 'PB' || pod.binding === 'CW' ? pages / 444 + 0.06 : 0;
			const edge = pod.binding === 'CW' ? 0.75 : 0.125;
			const width = (2 * pod.width + spine + 2 * edge) * 72;
			const height = (pod.height + 2 * edge) * 72;
			return send(res, 200, {
				width: width.toFixed(3),
				height: height.toFixed(3),
				unit: 'pt'
			});
		}
		if (req.method === 'POST' && url.pathname === '/print-jobs/') {
			const item = body.line_items?.[0];
			const p = item?.printable_normalization;
			if (!parsePod(p?.pod_package_id))
				return send(res, 400, { line_items: ['invalid pod_package_id'] });
			const problem = checkAddress(body.shipping_address);
			if (problem) return send(res, 400, { shipping_address: [problem] });
			const interiorOk = await isPdf(p.interior?.source_url);
			const coverOk = await isPdf(p.cover?.source_url);
			const job = {
				id: nextId++,
				external_id: body.external_id,
				title: item.title,
				quantity: item.quantity,
				pod: p.pod_package_id,
				address: body.shipping_address,
				shipping_level: body.shipping_level,
				contact_email: body.contact_email,
				interiorOk,
				coverOk,
				status: interiorOk && coverOk ? 'CREATED' : 'REJECTED',
				message: interiorOk && coverOk ? null : 'The files could not be downloaded.'
			};
			jobs.set(job.id, job);
			return send(res, 201, jobJson(job));
		}
		let m = url.pathname.match(/^\/print-jobs\/(\d+)\/$/);
		if (req.method === 'GET' && m) {
			const job = jobs.get(Number(m[1]));
			return job ? send(res, 200, jobJson(job)) : send(res, 404, { detail: 'Not found.' });
		}
		m = url.pathname.match(/^\/print-jobs\/(\d+)\/status\/$/);
		if (req.method === 'PUT' && m) {
			const job = jobs.get(Number(m[1]));
			if (!job) return send(res, 404, { detail: 'Not found.' });
			if (body.name !== 'CANCELED') return send(res, 400, { name: ['only CANCELED'] });
			if (
				!['CREATED', 'UNPAID', 'PAYMENT_IN_PROGRESS', 'PRODUCTION_DELAYED'].includes(
					job.status
				)
			)
				return send(res, 400, { detail: 'This print job can no longer be canceled.' });
			job.status = 'CANCELED';
			return send(res, 200, { name: 'CANCELED' });
		}
		return send(res, 404, { detail: 'Not found.' });
	} catch (error) {
		console.error(error);
		return send(res, 500, { detail: String(error) });
	}
});

server.listen(port, '127.0.0.1', () => console.log(`fake Lulu on ${port}`));
