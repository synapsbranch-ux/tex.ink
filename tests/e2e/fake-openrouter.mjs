// A fake OpenRouter for browser tests: streams a canned answer for each
// quick action, chosen from the prompt, with a small cost; with tools (the
// assistant) it plays an agent that compiles, reads, fixes and compiles
// again. Never use it outside tests.
import { createServer } from 'node:http';
import { crc32, deflateSync } from 'node:zlib';

const port = Number(process.env.FAKE_OPENROUTER_PORT ?? 4466);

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

/** A figure answer: a bar chart, teal once a change is asked for. */
function figure(prompt) {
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
	if (prompt.startsWith('Rephrase')) return 'The result is \\textbf{forty-two}.';
	if (prompt.startsWith('Explain this error')) {
		return 'LaTeX does not know the command \\undefinedcommand. Remove it or define it with \\newcommand.';
	}
	if (prompt.startsWith('Rewrite the source lines')) {
		return '```latex\n' + tagged(prompt, 'source').replace('\\undefinedcommand', '') + '\n```';
	}
	return 'OK.';
}

/** The agent's next move: a tool call, or null to answer with `text`. */
function agentStep(messages) {
	const since = messages.slice(messages.findLastIndex((m) => m.role === 'user') + 1);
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

createServer((req, res) => {
	if (req.method === 'POST' && req.url === '/api/v1/images') {
		let body = '';
		req.on('data', (chunk) => (body += chunk));
		req.on('end', () => {
			res.writeHead(200, { 'content-type': 'application/json' });
			res.end(
				JSON.stringify({
					created: Math.floor(Date.now() / 1000),
					data: [{ b64_json: png().toString('base64'), media_type: 'image/png' }],
					usage: { prompt_tokens: 20, completion_tokens: 0, cost: 0.04 }
				})
			);
		});
		return;
	}
	if (req.method !== 'POST' || req.url !== '/api/v1/chat/completions') {
		res.writeHead(404).end();
		return;
	}
	if (req.headers.authorization !== 'Bearer e2e-openrouter-key') {
		res.writeHead(401, { 'content-type': 'application/json' });
		res.end(JSON.stringify({ error: { message: 'bad key' } }));
		return;
	}
	let body = '';
	req.on('data', (chunk) => (body += chunk));
	req.on('end', () => {
		const request = JSON.parse(body);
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
		// Two pieces, to exercise streaming.
		const half = Math.ceil(text.length / 2);
		for (const piece of [text.slice(0, half), text.slice(half)]) {
			res.write(
				`data: ${JSON.stringify({ model: request.model, choices: [{ delta: { content: piece } }] })}\n\n`
			);
		}
		res.write(
			`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: 'stop' }] })}\n\n`
		);
		res.write(
			`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 100, completion_tokens: 20, cost: 0.0025 } })}\n\n`
		);
		res.end('data: [DONE]\n\n');
	});
}).listen(port, '127.0.0.1', () => console.log(`fake OpenRouter on ${port}`));
