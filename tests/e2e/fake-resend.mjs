// A stand-in for Resend's inbound email: test helpers "receive" an email,
// which is kept and announced to the server with a Svix-signed
// `email.received` webhook; the server then reads its body from the
// receiving API, as with the real service.
//
// Env: FAKE_RESEND_PORT (4501), FAKE_RESEND_API_KEY (re_test_e2e),
// FAKE_RESEND_WEBHOOK_SECRET (whsec_...), FAKE_RESEND_WEBHOOK_URL.
//
// Test helpers: POST /_test/receive {from, name?, subject, text, html?}
// answers {id, status} with the webhook's status; POST /_test/redeliver/<id>
// sends the same webhook again; POST /_test/reset.

import { createHmac, randomUUID } from 'node:crypto';
import { createServer } from 'node:http';

const port = Number(process.env.FAKE_RESEND_PORT ?? 4501);
const apiKey = process.env.FAKE_RESEND_API_KEY ?? 're_test_e2e';
const secret =
	process.env.FAKE_RESEND_WEBHOOK_SECRET ??
	`whsec_${Buffer.from('fake-resend-signing-key-0123456789').toString('base64')}`;
const webhookUrl = process.env.FAKE_RESEND_WEBHOOK_URL;

let emails = new Map();

function send(res, status, body) {
	res.writeHead(status, { 'content-type': 'application/json' });
	res.end(body === undefined ? '' : JSON.stringify(body));
}

async function readBody(req) {
	const chunks = [];
	for await (const chunk of req) chunks.push(chunk);
	return Buffer.concat(chunks).toString('utf8');
}

async function deliver(email) {
	if (!webhookUrl) return 0;
	const payload = JSON.stringify({
		type: 'email.received',
		created_at: new Date().toISOString(),
		data: {
			email_id: email.id,
			created_at: email.created_at,
			from: email.from,
			to: email.to,
			subject: email.subject,
			message_id: email.message_id,
			attachments: []
		}
	});
	const msgId = `msg_${randomUUID()}`;
	const ts = String(Math.floor(Date.now() / 1000));
	const key = Buffer.from(secret.replace(/^whsec_/, ''), 'base64');
	const sig = createHmac('sha256', key).update(`${msgId}.${ts}.${payload}`).digest('base64');
	const res = await fetch(webhookUrl, {
		method: 'POST',
		headers: {
			'content-type': 'application/json',
			'svix-id': msgId,
			'svix-timestamp': ts,
			'svix-signature': `v1,${sig}`
		},
		body: payload
	});
	return res.status;
}

const server = createServer(async (req, res) => {
	try {
		const url = new URL(req.url, `http://127.0.0.1:${port}`);
		const body = await readBody(req);
		let m = url.pathname.match(/^\/emails\/receiving\/([^/]+)$/);
		if (req.method === 'GET' && m) {
			if (req.headers.authorization !== `Bearer ${apiKey}`)
				return send(res, 401, { message: 'API key is invalid' });
			const email = emails.get(m[1]);
			if (!email) return send(res, 404, { message: 'Email not found' });
			return send(res, 200, {
				object: 'email',
				id: email.id,
				from: email.from,
				to: email.to,
				subject: email.subject,
				text: email.text,
				html: email.html,
				message_id: email.message_id,
				created_at: email.created_at,
				headers: { from: email.name ? `${email.name} <${email.from}>` : email.from }
			});
		}
		if (req.method === 'POST' && url.pathname === '/_test/receive') {
			const f = JSON.parse(body);
			const email = {
				id: randomUUID(),
				from: f.from,
				name: f.name ?? null,
				to: [f.to ?? 'support@example.com'],
				subject: f.subject ?? '',
				text: f.text ?? '',
				html: f.html ?? '',
				message_id: `<${randomUUID()}@mail.example.com>`,
				created_at: new Date().toISOString()
			};
			emails.set(email.id, email);
			return send(res, 200, { id: email.id, status: await deliver(email) });
		}
		m = url.pathname.match(/^\/_test\/redeliver\/([^/]+)$/);
		if (req.method === 'POST' && m) {
			const email = emails.get(m[1]);
			if (!email) return send(res, 404, { message: 'Email not found' });
			return send(res, 200, { id: email.id, status: await deliver(email) });
		}
		if (req.method === 'POST' && url.pathname === '/_test/reset') {
			emails = new Map();
			return send(res, 200, { ok: true });
		}
		return send(res, 404, { message: 'Not found' });
	} catch (error) {
		console.error(error);
		return send(res, 500, { message: String(error) });
	}
});

server.listen(port, '127.0.0.1', () => console.log(`fake Resend on ${port}`));
