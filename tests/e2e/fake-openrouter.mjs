// A fake OpenRouter for browser tests: streams a canned answer for each
// quick action, chosen from the prompt, with a small cost; with tools (the
// assistant) it plays an agent that compiles, reads, fixes and compiles
// again. Never use it outside tests.
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { crc32, deflateSync } from 'node:zlib';

const port = Number(process.env.FAKE_OPENROUTER_PORT ?? 4466);
/** The product video (tests/e2e/demo) streams slowly, like a real model. */
const demo = process.env.FAKE_OPENROUTER_DEMO === '1';
/** A picture the video's image generation returns, rendered beforehand. */
const demoImage = process.env.FAKE_OPENROUTER_DEMO_IMAGE;

/** The text between `<name-…>` tags in the prompt. */
function tagged(text, name) {
	const match = new RegExp(`<${name}-[0-9a-f]+>\\n([\\s\\S]*?)\\n</${name}-[0-9a-f]+>`).exec(
		text
	);
	return match ? match[1] : '';
}

const BAR_CHART = `\\usepackage{pgfplots}
\\pgfplotsset{compat=1.18}
\\begin{tikzpicture}
\\begin{axis}[ybar, bar width=18pt, ymin=0, ymax=100, ylabel={Accuracy (\\%)},
  symbolic x coords={Baseline,Ours,Ours+aug}, xtick=data, nodes near coords,
  width=9cm, height=6cm, COLOR]
\\addplot coordinates {(Baseline,71) (Ours,84) (Ours+aug,91)};
\\end{axis}
\\end{tikzpicture}`;

const LINE_CHART = `\\usepackage{pgfplots}
\\pgfplotsset{compat=1.18}
\\begin{tikzpicture}
\\begin{axis}[width=11cm, height=6cm, xlabel={Hour of the day}, ylabel={Power (MW)},
  xmin=0, xmax=24, ymin=0, ymax=60, xtick={0,4,...,24}, grid=major, grid style={gray!20},
  legend pos=north west, legend cell align=left, thick]
\\addplot[COLOR, mark=none, line width=1.4pt] coordinates {(0,22) (2,25) (4,31) (6,28) (8,19) (10,14) (12,17) (14,26) (16,38) (18,47) (20,44) (22,35) (24,29)};
\\addlegendentry{Measured}
\\addplot[orange!85!black, dashed, line width=1.4pt] coordinates {(0,21) (2,26) (4,29) (6,27) (8,21) (10,15) (12,16) (14,24) (16,36) (18,45) (20,46) (22,36) (24,28)};
\\addlegendentry{Forecast}
\\end{axis}
\\end{tikzpicture}`;

/** A figure answer: a bar chart, teal once a change is asked for. */
function figure(prompt) {
	if (prompt.includes('wind power') || prompt.includes('Hour of the day')) {
		return LINE_CHART.replace(
			'COLOR',
			prompt.includes('requested-change') ? 'teal!70!black' : 'blue!70!black'
		);
	}
	const color = prompt.includes('requested-change') ? 'fill=teal!60' : 'fill=blue!50';
	return BAR_CHART.replace('COLOR', `every axis plot/.append style={${color}}`);
}

/** A small PNG: a soft gradient, so the browser can show it. */
function png(width = 96, height = 64) {
	const chunk = (type, data) => {
		const len = Buffer.alloc(4);
		len.writeUInt32BE(data.length);
		const body = Buffer.concat([Buffer.from(type), data]);
		const crc = Buffer.alloc(4);
		crc.writeUInt32BE(crc32(body) >>> 0);
		return Buffer.concat([len, body, crc]);
	};
	const header = Buffer.alloc(13);
	header.writeUInt32BE(width, 0);
	header.writeUInt32BE(height, 4);
	header[8] = 8;
	header[9] = 2;
	const rows = [];
	for (let y = 0; y < height; y++) {
		rows.push(0);
		for (let x = 0; x < width; x++) {
			rows.push(40 + Math.round((x / width) * 150), 90 + Math.round((y / height) * 120), 200);
		}
	}
	return Buffer.concat([
		Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
		chunk('IHDR', header),
		chunk('IDAT', deflateSync(Buffer.from(rows))),
		chunk('IEND', Buffer.alloc(0))
	]);
}

function answer(prompt) {
	if (prompt.startsWith('Draw this figure') || prompt.startsWith('Change this figure')) {
		return figure(prompt);
	}
	if (prompt.startsWith('Rephrase') && prompt.includes('pretty good at guessing')) {
		return 'Our model predicts the power output of the turbines with high accuracy.';
	}
	if (prompt.startsWith('Rephrase')) return 'The result is \\textbf{forty-two}.';
	if (prompt.startsWith('Explain this error')) {
		return 'LaTeX does not know the command \\undefinedcommand. Remove it or define it with \\newcommand.';
	}
	if (prompt.startsWith('Rewrite the source lines')) {
		return '```latex\n' + tagged(prompt, 'source').replace('\\undefinedcommand', '') + '\n```';
	}
	return 'OK.';
}

const INTRO_1 = `Wind power is now one of the largest sources of electricity in Europe.
Its output, however, follows the weather.
Grid operators balance supply and demand every few minutes,
so a forecast that misses by a few megawatts has a real cost.
`;
const INTRO_2 = `This thesis asks how far a neural network can push day-ahead forecasts.
We model the output $P_t$ of a wind farm as
\\begin{equation}
  P_t = f_\\theta(v_t, d_t, T_t) + \\varepsilon_t,
\\end{equation}
where $v_t$ is the wind speed, $d_t$ its direction and $T_t$ the temperature.
`;

/** The video's agent: reads, writes the introduction in two steps, compiles. */
function introStep(since) {
	const done = since.filter((m) => m.role === 'tool').length;
	const steps = [
		{ call: ['read_file', { path: 'main.tex' }] },
		{ call: ['find_package', { query: 'amsmath' }] },
		{
			call: [
				'edit_file',
				{
					path: 'main.tex',
					old_text: '\\section{Introduction}\n',
					new_text: '\\section{Introduction}\n' + INTRO_1 + '\n'
				}
			]
		},
		{
			call: [
				'edit_file',
				{ path: 'main.tex', old_text: INTRO_1, new_text: INTRO_1 + '\n' + INTRO_2 }
			]
		},
		{ call: ['compile', {}] },
		{
			text: 'I wrote a two-paragraph introduction: the problem (why wind forecasts matter to grid operators) and the approach, with the model as a numbered equation. The document compiles without errors.'
		}
	];
	return steps[Math.min(done, steps.length - 1)];
}

/** The agent's next move: a tool call, or null to answer with `text`. */
function agentStep(messages) {
	const since = messages.slice(messages.findLastIndex((m) => m.role === 'user') + 1);
	const request = messages.findLast((m) => m.role === 'user')?.content ?? '';
	if (request.includes('Write the introduction')) return introStep(since);
	const last = since.filter((m) => m.role === 'tool').at(-1)?.content ?? '';
	const asked = since.length ? '' : (messages.at(-1)?.content ?? '');
	if (!last && asked.includes('which I pointed at')) {
		const path = /The file (\S+), which I pointed at/.exec(asked)?.[1] ?? 'the file';
		const lines = tagged(asked, 'file').split('\n').length;
		return { text: `I read ${path}: it has ${lines} lines and starts the introduction.` };
	}
	if (!last) return { call: ['compile', {}] };
	if (last.includes('Errors: 0.')) {
		return {
			text: 'The document compiles now: I removed \\undefinedcommand, which LaTeX does not know.'
		};
	}
	if (last.includes('Result: ')) return { call: ['read_file', { path: 'main.tex' }] };
	if (/^\s*\d+\| /m.test(last)) {
		return {
			call: [
				'edit_file',
				{ path: 'main.tex', old_text: '\\undefinedcommand\n', new_text: '' }
			]
		};
	}
	if (last.includes('Done.')) return { call: ['compile', {}] };
	return { text: 'I could not finish this task.' };
}

let calls = 0;

/** The key of the last chat call, for tests that check whose key paid. */
let lastKey = '';
let lastModel = '';
/** How many reference pictures the last image call carried. */
let lastImageReferences = 0;

createServer((req, res) => {
	if (req.method === 'POST' && req.url === '/api/v1/images') {
		let body = '';
		req.on('data', (chunk) => (body += chunk));
		req.on('end', () => {
			lastImageReferences = JSON.parse(body).input_references?.length ?? 0;
			res.writeHead(200, { 'content-type': 'application/json' });
			res.end(
				JSON.stringify({
					created: Math.floor(Date.now() / 1000),
					data: [
						{
							b64_json: (demoImage ? readFileSync(demoImage) : png()).toString(
								'base64'
							),
							media_type: 'image/png'
						}
					],
					usage: { prompt_tokens: 20, completion_tokens: 0, cost: 0.04 }
				})
			);
		});
		return;
	}
	// Members' own keys (bring your own key): any `sk-or-v1-…` key works
	// unless it says it is revoked.
	const ownKey = (auth) =>
		/^Bearer sk-or-v1-[\w-]{16,}$/.test(auth ?? '') && !auth.includes('revoked');
	if (req.method === 'GET' && req.url === '/api/v1/key') {
		const ok = ownKey(req.headers.authorization);
		res.writeHead(ok ? 200 : 401, { 'content-type': 'application/json' });
		res.end(
			JSON.stringify(
				ok
					? { data: { label: 'test key', limit: 10, usage: 0.42 } }
					: { error: { message: 'No auth credentials found' } }
			)
		);
		return;
	}
	if (req.method === 'GET' && req.url === '/_test/last-key') {
		res.writeHead(200, { 'content-type': 'application/json' });
		res.end(
			JSON.stringify({
				key: lastKey,
				model: lastModel,
				image_references: lastImageReferences
			})
		);
		return;
	}
	if (req.method !== 'POST' || req.url !== '/api/v1/chat/completions') {
		res.writeHead(404).end();
		return;
	}
	lastKey = (req.headers.authorization ?? '').replace(/^Bearer /, '');
	if (
		req.headers.authorization !== 'Bearer e2e-openrouter-key' &&
		!ownKey(req.headers.authorization)
	) {
		res.writeHead(401, { 'content-type': 'application/json' });
		res.end(JSON.stringify({ error: { message: 'bad key' } }));
		return;
	}
	let body = '';
	req.on('data', (chunk) => (body += chunk));
	req.on('end', () => {
		const request = JSON.parse(body);
		lastModel = request.model;
		// The video's model thinks a moment before each step.
		setTimeout(() => respond(request), demo && request.tools?.length ? 900 : 0);
	});
	const respond = (request) => {
		res.writeHead(200, { 'content-type': 'text/event-stream' });
		res.write(': OPENROUTER PROCESSING\n\n');
		let text;
		if (request.tools?.length) {
			const step = agentStep(request.messages);
			if (step.call) {
				const [name, args] = step.call;
				const delta = {
					tool_calls: [
						{
							index: 0,
							id: `call_${++calls}`,
							type: 'function',
							function: { name, arguments: JSON.stringify(args) }
						}
					]
				};
				res.write(
					`data: ${JSON.stringify({ model: request.model, choices: [{ delta, finish_reason: 'tool_calls' }] })}\n\n`
				);
				res.write(
					`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 300, completion_tokens: 20, cost: 0.002 } })}\n\n`
				);
				res.end('data: [DONE]\n\n');
				return;
			}
			text = step.text;
		} else {
			text = answer(request.messages.at(-1).content);
		}
		// Two pieces, to exercise streaming; word by word for the video.
		const half = Math.ceil(text.length / 2);
		const pieces = demo
			? (text.match(/\S+\s*/g) ?? [text])
			: [text.slice(0, half), text.slice(half)];
		const finish = () => {
			res.write(
				`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: 'stop' }] })}\n\n`
			);
			res.write(
				`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 100, completion_tokens: 20, cost: 0.0025 } })}\n\n`
			);
			res.end('data: [DONE]\n\n');
		};
		const send = (i) => {
			if (i >= pieces.length) return finish();
			res.write(
				`data: ${JSON.stringify({ model: request.model, choices: [{ delta: { content: pieces[i] } }] })}\n\n`
			);
			if (demo) setTimeout(() => send(i + 1), 45);
			else send(i + 1);
		};
		send(0);
	};
}).listen(port, '127.0.0.1', () => console.log(`fake OpenRouter on ${port}`));
