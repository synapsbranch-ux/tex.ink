// A fake OpenRouter for browser tests: streams a canned answer for each
// quick action, chosen from the prompt, with a small cost. Never use it
// outside tests.
import { createServer } from 'node:http';

const port = Number(process.env.FAKE_OPENROUTER_PORT ?? 4466);

/** The text between `<name-…>` tags in the prompt. */
function tagged(text, name) {
	const match = new RegExp(`<${name}-[0-9a-f]+>\\n([\\s\\S]*?)\\n</${name}-[0-9a-f]+>`).exec(
		text
	);
	return match ? match[1] : '';
}

function answer(prompt) {
	if (prompt.startsWith('Rephrase')) return 'The result is \\textbf{forty-two}.';
	if (prompt.startsWith('Explain this error')) {
		return 'LaTeX does not know the command \\undefinedcommand. Remove it or define it with \\newcommand.';
	}
	if (prompt.startsWith('Rewrite the source lines')) {
		return '```latex\n' + tagged(prompt, 'source').replace('\\undefinedcommand', '') + '\n```';
	}
	return 'OK.';
}

createServer((req, res) => {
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
		const prompt = request.messages.at(-1).content;
		const text = answer(prompt);
		res.writeHead(200, { 'content-type': 'text/event-stream' });
		res.write(': OPENROUTER PROCESSING\n\n');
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
