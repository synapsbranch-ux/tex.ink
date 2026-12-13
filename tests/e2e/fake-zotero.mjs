// A small fake of Zotero for tests: the OAuth 1.0a exchange (signatures
// are checked like zotero.org does), and the Web API v3 calls TexInk makes:
// groups, collections, top items with their BibTeX export, item keys,
// quick search, library versions with If-Modified-Since-Version, key
// deletion, and 429 with Retry-After.
//
// Web and API share one port; point both zotero.web_url and
// zotero.api_url at it.
//
// Test helpers: POST /_test/reset, POST /_test/edit {key, title} (renames
// an item, which changes Zotero's own BibTeX key), POST /_test/add
// {collection, title, author, year}, POST /_test/busy {count} (the next
// API calls answer 429), GET /_test/keys (live API keys), GET /_test/calls.

import { createServer } from 'node:http';
import { createHmac, randomBytes } from 'node:crypto';

const port = Number(process.env.FAKE_ZOTERO_PORT ?? 4488);
const clientKey = process.env.FAKE_ZOTERO_CLIENT_KEY ?? 'e2e-zotero-client';
const clientSecret = process.env.FAKE_ZOTERO_CLIENT_SECRET ?? 'e2e-zotero-secret';
const base = `http://127.0.0.1:${port}`;

const user = { id: 475425, username: 'ada-reads' };
const group = { id: 9001, name: 'Lab Reading Group' };

let requestTokens, apiKeys, libraries, busy, calls;

function slug(text) {
	return (
		text
			.toLowerCase()
			.replace(/[^a-z0-9 ]/g, '')
			.split(' ')
			.filter((w) => w && !['a', 'an', 'the', 'on', 'of'].includes(w))[0] ?? 'untitled'
	);
}

function bibtex(item) {
	const last = item.author.split(',')[0].trim();
	const key = `${slug(last)}_${slug(item.title)}_${item.year}`;
	return `\n@${item.type === 'book' ? 'book' : 'article'}{${key},\n\ttitle = {${item.title}},\n\tauthor = {${item.author}},\n\tyear = {${item.year}},\n}\n`;
}

function newLibrary(items) {
	return { version: 10, items: new Map(items.map((i) => [i.key, { version: 10, ...i }])) };
}

function reset() {
	requestTokens = new Map();
	apiKeys = new Map();
	busy = 0;
	calls = [];
	libraries = new Map([
		[
			`/users/${user.id}`,
			{
				...newLibrary([
					{
						key: 'LOVE1843',
						title: 'Notes on the Analytical Engine',
						author: 'Lovelace, Ada',
						year: '1843',
						collections: ['THESIS01']
					},
					{
						key: 'TURI1936',
						title: 'On Computable Numbers',
						author: 'Turing, Alan',
						year: '1936',
						collections: ['THESIS01']
					},
					{
						key: 'KNUT1984',
						title: 'Literate Programming',
						author: 'Knuth, Donald',
						year: '1984',
						extra: 'Citation Key: knuth1984',
						collections: []
					},
					{
						key: 'LAMP1994',
						title: 'LaTeX: A Document Preparation System',
						author: 'Lamport, Leslie',
						year: '1994',
						type: 'book',
						collections: ['OTHER001']
					},
					{
						key: 'NOTE0001',
						title: '',
						author: '',
						year: '',
						itemType: 'note',
						collections: ['THESIS01']
					}
				]),
				collections: [
					{ key: 'THESIS01', name: 'Thesis', parent: false },
					{ key: 'OTHER001', name: 'Side reading', parent: false }
				]
			}
		],
		[
			`/groups/${group.id}`,
			{
				...newLibrary([
					{
						key: 'SHAN1948',
						title: 'A Mathematical Theory of Communication',
						author: 'Shannon, Claude',
						year: '1948',
						collections: []
					}
				]),
				collections: []
			}
		]
	]);
}
reset();

const enc = (s) =>
	encodeURIComponent(s).replace(
		/[!'()*]/g,
		(c) => '%' + c.charCodeAt(0).toString(16).toUpperCase()
	);

function parseOAuth(header) {
	if (!header?.startsWith('OAuth ')) return null;
	const params = {};
	for (const part of header.slice(6).split(',')) {
		const m = part.trim().match(/^([^=]+)="(.*)"$/);
		if (m) params[decodeURIComponent(m[1])] = decodeURIComponent(m[2]);
	}
	return params;
}

function verify(method, url, params, tokenSecret) {
	const { oauth_signature: signature, ...rest } = params;
	const normalized = Object.entries(rest)
		.map(([k, v]) => [enc(k), enc(v)])
		.sort(([a, x], [b, y]) => (a === b ? (x < y ? -1 : 1) : a < b ? -1 : 1))
		.map(([k, v]) => `${k}=${v}`)
		.join('&');
	const baseString = `${method}&${enc(url)}&${enc(normalized)}`;
	const expected = createHmac('sha1', `${enc(clientSecret)}&${enc(tokenSecret ?? '')}`)
		.update(baseString)
		.digest('base64');
	return (
		params.oauth_consumer_key === clientKey &&
		params.oauth_signature_method === 'HMAC-SHA1' &&
		signature === expected
	);
}

function send(res, status, body, headers = {}) {
	const isText = typeof body === 'string';
	res.writeHead(status, {
		'content-type': isText ? 'application/x-www-form-urlencoded' : 'application/json',
		...headers
	});
	res.end(body === undefined ? '' : isText ? body : JSON.stringify(body));
}

function itemJson(lib, prefix, item) {
	const itemType = item.itemType ?? (item.type === 'book' ? 'book' : 'journalArticle');
	const last = item.author.split(',')[0].trim();
	return {
		key: item.key,
		version: item.version,
		library: { type: prefix.startsWith('/users') ? 'user' : 'group' },
		meta: { creatorSummary: last, parsedDate: item.year },
		data: {
			key: item.key,
			itemType,
			title: item.title,
			extra: item.extra ?? '',
			collections: item.collections
		},
		...(itemType === 'note' ? {} : { bibtex: bibtex(item) })
	};
}

function api(req, res, url) {
	const key = req.headers['zotero-api-key'];
	const owner = key && apiKeys.get(key);
	if (req.method === 'DELETE') {
		const m = url.pathname.match(/^\/keys\/(.+)$/);
		if (m && apiKeys.delete(decodeURIComponent(m[1]))) return send(res, 204);
		return send(res, 404, 'Not found');
	}
	if (!owner) return send(res, 403, 'Forbidden');
	if (busy > 0) {
		busy -= 1;
		return send(res, 429, 'Too many requests', { 'Retry-After': '2' });
	}
	calls.push(url.pathname + url.search);
	let m = url.pathname.match(/^\/users\/(\d+)\/groups$/);
	if (m) {
		if (Number(m[1]) !== user.id) return send(res, 403, 'Forbidden');
		return send(res, 200, [{ id: group.id, data: { id: group.id, name: group.name } }]);
	}
	m = url.pathname.match(/^(\/(?:users|groups)\/\d+)\/(.*)$/);
	if (!m) return send(res, 404, 'Not found');
	const [, prefix, rest] = m;
	if (prefix === `/users/${user.id}` ? false : prefix !== `/groups/${group.id}`)
		return send(res, 403, 'Forbidden');
	const lib = libraries.get(prefix);
	const headers = { 'Last-Modified-Version': String(lib.version) };
	const start = Number(url.searchParams.get('start') ?? 0);
	const limit = Math.min(Number(url.searchParams.get('limit') ?? 25), 100);
	const page = (list) => {
		headers['Total-Results'] = String(list.length);
		return list.slice(start, start + limit);
	};
	if (rest === 'collections') {
		return send(
			res,
			200,
			page(lib.collections).map((c) => ({
				key: c.key,
				version: lib.version,
				data: { key: c.key, name: c.name, parentCollection: c.parent }
			})),
			headers
		);
	}
	let items = [...lib.items.values()];
	const since = req.headers['if-modified-since-version'];
	if (rest === 'items/top' || /^collections\/[^/]+\/items\/top$/.test(rest)) {
		if (since !== undefined && Number(since) >= lib.version)
			return send(res, 304, undefined, headers);
		const c = rest.match(/^collections\/([^/]+)\//)?.[1];
		if (c) {
			if (!lib.collections.some((x) => x.key === c)) return send(res, 404, 'Not found');
			items = items.filter((i) => i.collections.includes(c));
		}
		const q = url.searchParams.get('q')?.toLowerCase();
		if (q)
			items = items.filter((i) =>
				`${i.title} ${i.author} ${i.year}`.toLowerCase().includes(q)
			);
		return send(
			res,
			200,
			page(items).map((i) => itemJson(lib, prefix, i)),
			headers
		);
	}
	if (rest === 'items') {
		const keys = (url.searchParams.get('itemKey') ?? '').split(',').filter(Boolean);
		items = items.filter((i) => keys.includes(i.key));
		return send(
			res,
			200,
			page(items).map((i) => itemJson(lib, prefix, i)),
			headers
		);
	}
	return send(res, 404, 'Not found');
}

async function readBody(req) {
	const chunks = [];
	for await (const c of req) chunks.push(c);
	return Buffer.concat(chunks);
}

const server = createServer(async (req, res) => {
	const url = new URL(req.url, base);
	const body = await readBody(req);
	try {
		if (req.method === 'POST' && url.pathname === '/oauth/request') {
			const params = parseOAuth(req.headers.authorization);
			if (!params || !verify('POST', `${base}/oauth/request`, params, ''))
				return send(res, 401, 'bad signature');
			const token = randomBytes(8).toString('hex');
			const secret = randomBytes(8).toString('hex');
			requestTokens.set(token, { secret, callback: params.oauth_callback, verifier: null });
			return send(
				res,
				200,
				`oauth_token=${token}&oauth_token_secret=${secret}&oauth_callback_confirmed=true`
			);
		}
		if (req.method === 'GET' && url.pathname === '/oauth/authorize') {
			// The person allows access straight away (or declines with ?decline=1).
			const token = url.searchParams.get('oauth_token');
			const pending = requestTokens.get(token);
			if (!pending) return send(res, 400, 'unknown token');
			const back = new URL(pending.callback);
			back.searchParams.set('oauth_token', token);
			if (url.searchParams.get('library_access') !== '1') return send(res, 400, 'no access');
			if (!url.searchParams.has('decline')) {
				pending.verifier = randomBytes(6).toString('hex');
				back.searchParams.set('oauth_verifier', pending.verifier);
			}
			return send(res, 302, undefined, { location: back.toString() });
		}
		if (req.method === 'POST' && url.pathname === '/oauth/access') {
			const params = parseOAuth(req.headers.authorization);
			const pending = params && requestTokens.get(params.oauth_token);
			if (
				!pending ||
				!verify('POST', `${base}/oauth/access`, params, pending.secret) ||
				params.oauth_verifier !== pending.verifier
			)
				return send(res, 401, 'bad signature');
			requestTokens.delete(params.oauth_token);
			const apiKey = randomBytes(12).toString('hex');
			apiKeys.set(apiKey, user.id);
			return send(
				res,
				200,
				`oauth_token=${apiKey}&oauth_token_secret=${apiKey}&userID=${user.id}&username=${user.username}`
			);
		}

		// Test helpers.
		if (url.pathname.startsWith('/_test/')) {
			const input = body.length ? JSON.parse(body.toString()) : {};
			const personal = libraries.get(`/users/${user.id}`);
			switch (url.pathname) {
				case '/_test/reset':
					reset();
					return send(res, 200, { ok: true });
				case '/_test/edit': {
					const item = personal.items.get(input.key);
					if (!item) return send(res, 404, { ok: false });
					personal.version += 1;
					Object.assign(item, { title: input.title, version: personal.version });
					return send(res, 200, { ok: true });
				}
				case '/_test/add': {
					personal.version += 1;
					const key = randomBytes(4).toString('hex').toUpperCase();
					personal.items.set(key, {
						key,
						version: personal.version,
						title: input.title,
						author: input.author,
						year: String(input.year),
						collections: input.collection ? [input.collection] : []
					});
					return send(res, 200, { key });
				}
				case '/_test/busy':
					busy = Number(input.count ?? 1);
					return send(res, 200, { ok: true });
				case '/_test/keys':
					return send(res, 200, [...apiKeys.keys()]);
				case '/_test/calls':
					return send(res, 200, calls);
			}
			return send(res, 404, { ok: false });
		}
		return api(req, res, url);
	} catch (error) {
		console.error(error);
		return send(res, 500, String(error));
	}
});

server.listen(port, '127.0.0.1', () => console.log(`fake Zotero on ${port}`));
