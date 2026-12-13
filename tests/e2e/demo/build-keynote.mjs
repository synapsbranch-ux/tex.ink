// Edits the keynote video from the footage keynote.spec.ts recorded:
//   node demo/build-keynote.mjs [out.mp4]
// Title cards and captions are drawn with Chromium (Inter Display), the app
// sits in a rounded window on a dark stage, the frame eases in on the marked
// details, and every cut is a cross-fade. Needs ffmpeg on the PATH.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { chromium } from '@playwright/test';

const DIR = new URL('../demo-output/keynote/', import.meta.url).pathname;
const WORK = `${DIR}build/`;
const OUT = process.argv[2] ?? `${DIR}texink-keynote.mp4`;
const W = 1920;
const H = 1080;
const FPS = 30;
const APP = { x: 240, y: 40, w: 1440, h: 900 };
const PHONE = { x: 1170, y: 118, w: 390, h: 844 };
const FADE = 0.6;
const CARD = 3.0;

const recorded = JSON.parse(readFileSync(`${DIR}marks.json`, 'utf8'));
const { mobile, marks, mobileMarks } = recorded;
// Playwright moves the page's video into the test's folder once it ends.
const main = existsSync(recorded.main)
	? recorded.main
	: `${DIR}../${readdirSync(`${DIR}..`).find((d) => d.startsWith('keynote-TexInk'))}/video.webm`;
rmSync(WORK, { recursive: true, force: true });
mkdirSync(WORK, { recursive: true });

const duration = (file) =>
	Number(
		execFileSync('ffprobe', [
			'-v',
			'error',
			'-show_entries',
			'format=duration',
			'-of',
			'csv=p=0',
			file
		]).toString()
	);
// The recording starts when the page opens, a moment before the test's clock.
const close = marks.find((m) => m.kind === 'close');
const offset = close ? Math.max(0, duration(main) - close.t) : 0;

// ------------------------------------------------------------------ stills
const browser = await chromium.launch(
	process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}
);
const page = await browser.newPage({ viewport: { width: W, height: H } });
const STAGE = `background:#07080b;background-image:
	radial-gradient(1200px 700px at 50% -10%, rgba(76,110,245,.22), transparent 70%),
	radial-gradient(900px 600px at 50% 120%, rgba(20,184,166,.10), transparent 70%);`;
const FONT = `font-family:'Inter Display','Inter',sans-serif;-webkit-font-smoothing:antialiased;`;

async function still(name, body, transparent = false) {
	await page.setContent(
		`<html><body style="margin:0;width:${W}px;height:${H}px;overflow:hidden;${
			transparent ? 'background:transparent' : STAGE
		};${FONT}">${body}</body></html>`
	);
	await page.evaluate(() => document.fonts.ready);
	const path = `${WORK}${name}.png`;
	await page.screenshot({ path, omitBackground: transparent });
	return path;
}

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
const stage = await still('stage', '');
const windowShadow = await still(
	'window',
	`<div style="position:absolute;left:${APP.x}px;top:${APP.y}px;width:${APP.w}px;height:${APP.h}px;border-radius:14px;
	box-shadow:0 40px 120px rgba(0,0,0,.65),0 0 0 1px rgba(255,255,255,.08)"></div>`
);
const phoneStage = await still(
	'phone',
	`<div style="position:absolute;left:250px;top:390px;width:760px;color:#fff">
		<div style="font-size:84px;font-weight:600;letter-spacing:-.025em;line-height:1.05">On your phone, too.</div>
		<div style="margin-top:26px;font-size:34px;color:#9ba3b4;line-height:1.35">Write, read the PDF and ask the assistant.</div>
	</div>
	<div style="position:absolute;left:${PHONE.x - 16}px;top:${PHONE.y - 16}px;width:${PHONE.w + 32}px;height:${PHONE.h + 32}px;
	border-radius:62px;background:#16181d;box-shadow:0 40px 120px rgba(0,0,0,.7),inset 0 0 0 2px #2b2f37"></div>`
);
const mask = async (name, w, h, r) => {
	await page.setViewportSize({ width: w, height: h });
	await page.setContent(
		`<body style="margin:0;background:#000"><div style="width:${w}px;height:${h}px;border-radius:${r}px;background:#fff"></div></body>`
	);
	const path = `${WORK}${name}.png`;
	await page.screenshot({ path });
	await page.setViewportSize({ width: W, height: H });
	return path;
};
const appMask = await mask('app-mask', APP.w, APP.h, 14);
const phoneMask = await mask('phone-mask', PHONE.w, PHONE.h, 46);

const text = (name, html, top) =>
	still(
		name,
		`<div style="position:absolute;left:0;right:0;top:${top}px;text-align:center;color:#fff">${html}</div>`,
		true
	);
const caption = (name, words) =>
	text(
		name,
		`<span style="display:inline-block;padding:12px 26px;border-radius:999px;background:rgba(255,255,255,.07);
		border:1px solid rgba(255,255,255,.10);font-size:30px;font-weight:500;letter-spacing:-.005em;color:#e8ebf2">${esc(words)}</span>`,
		APP.y + APP.h + 38
	);

// ------------------------------------------------------------------ ffmpeg
const enc = [
	'-c:v',
	'libx264',
	'-preset',
	'medium',
	'-crf',
	'18',
	'-pix_fmt',
	'yuv420p',
	'-r',
	String(FPS)
];
const run = (args) =>
	execFileSync('ffmpeg', ['-y', '-loglevel', 'error', ...args], { stdio: 'inherit' });
const ease = (a) => `(st(0,clip((t-${a.toFixed(3)})/0.8,0,1));ld(0)*ld(0)*(3-2*ld(0)))`;

/** A title card: the words rise and fade in over the stage. */
async function card(name, title, sub, size = 92, seconds = CARD) {
	const t = await text(
		`${name}-title`,
		`<div style="font-size:${size}px;font-weight:600;letter-spacing:-.03em;line-height:1.05">${esc(title)}</div>`,
		sub ? 430 : 480
	);
	const s = sub
		? await text(
				`${name}-sub`,
				`<div style="font-size:36px;font-weight:400;color:#9ba3b4;max-width:1300px;margin:0 auto;line-height:1.35">${esc(sub)}</div>`,
				size > 120 ? 600 : 560
			)
		: null;
	const out = `${WORK}${name}.mp4`;
	const rise = (a) => `'18*(1-${ease(a)})'`;
	const inputs = [
		'-loop',
		'1',
		'-t',
		String(seconds),
		'-i',
		stage,
		'-loop',
		'1',
		'-t',
		String(seconds),
		'-i',
		t
	];
	let graph = `[1:v]format=rgba,fade=t=in:st=0.15:d=0.7:alpha=1[t];[0:v][t]overlay=0:${rise(0.15)}[a]`;
	if (s) {
		inputs.push('-loop', '1', '-t', String(seconds), '-i', s);
		graph += `;[2:v]format=rgba,fade=t=in:st=0.55:d=0.7:alpha=1[s];[a][s]overlay=0:${rise(0.55)}[a2]`;
	}
	graph += `;[${s ? 'a2' : 'a'}]fps=${FPS},format=yuv420p[v]`;
	run([...inputs, '-filter_complex', graph, '-map', '[v]', ...enc, out]);
	return { file: out, seconds };
}

/** Eased zooms: the frame scales up around the marked element and back. */
function zoomFilter(zooms) {
	if (!zooms.length) return '';
	let z = '1';
	let cx = String(APP.w / 2);
	let cy = String(APP.h / 2);
	for (const { a, b, rect } of zooms) {
		const s = Math.min(1.75, 0.86 * Math.min(APP.w / rect.width, APP.h / rect.height));
		if (s < 1.15) continue;
		const p = `(${ease(a)}-${ease(b)})`;
		z += `+${(s - 1).toFixed(3)}*${p}`;
		cx += `+${(rect.x + rect.width / 2 - APP.w / 2).toFixed(1)}*${p}`;
		cy += `+${(rect.y + rect.height / 2 - APP.h / 2).toFixed(1)}*${p}`;
	}
	if (z === '1') return '';
	// zoompan works in whole input pixels: on a doubled frame the motion moves
	// in half pixels, which keeps the glide smooth.
	const k = 2;
	const t = (e) => e.replaceAll('(t-', '(it-');
	return (
		`,scale=${APP.w * k}:${APP.h * k}:flags=lanczos` +
		`,zoompan=d=1:fps=${FPS}:s=${APP.w}x${APP.h}:z='${t(z)}'` +
		`:x='clip(${k}*(${t(cx)})-iw/zoom/2,0,iw-iw/zoom)':y='clip(${k}*(${t(cy)})-ih/zoom/2,0,ih-ih/zoom)'`
	);
}

/** One scene of the app: its window on the stage, zooms and captions. */
async function sceneClip(name, from, to, captions, zooms) {
	const seconds = to - from;
	const inputs = [
		'-ss',
		(from + offset).toFixed(3),
		'-t',
		seconds.toFixed(3),
		'-i',
		main,
		'-loop',
		'1',
		'-t',
		seconds.toFixed(3),
		'-i',
		stage,
		'-loop',
		'1',
		'-t',
		seconds.toFixed(3),
		'-i',
		windowShadow,
		'-loop',
		'1',
		'-t',
		seconds.toFixed(3),
		'-i',
		appMask
	];
	let graph =
		`[0:v]fps=${FPS},setpts=PTS-STARTPTS${zoomFilter(zooms)},format=rgba[app];` +
		`[3:v]format=gray[m];[app][m]alphamerge[win];` +
		`[1:v][2:v]overlay=0:0[bg];[bg][win]overlay=${APP.x}:${APP.y}[c0]`;
	let last = 'c0';
	for (const [i, c] of captions.entries()) {
		const png = await caption(`${name}-cap${i}`, c.text);
		inputs.push('-loop', '1', '-t', seconds.toFixed(3), '-i', png);
		const k = 4 + i;
		const out = c.b - 0.4;
		graph +=
			`;[${k}:v]format=rgba,fade=t=in:st=${c.a.toFixed(2)}:d=0.4:alpha=1,fade=t=out:st=${out.toFixed(2)}:d=0.4:alpha=1[k${i}]` +
			`;[${last}][k${i}]overlay=0:0:enable='between(t,${c.a.toFixed(2)},${c.b.toFixed(2)})'[c${i + 1}]`;
		last = `c${i + 1}`;
	}
	graph += `;[${last}]format=yuv420p[v]`;
	const file = `${WORK}${name}.mp4`;
	run([...inputs, '-filter_complex', graph, '-map', '[v]', ...enc, file]);
	return { file, seconds };
}

// ------------------------------------------------------------------ edit
const segments = [];
segments.push(
	await card(
		'open',
		'TexInk',
		'LaTeX, written together. With an assistant that writes with you.',
		168,
		4.2
	)
);

const scenes = marks.filter((m) => m.kind === 'scene');
const stop = marks.find((m) => m.kind === 'end')?.t ?? marks.at(-1).t;
for (const [i, s] of scenes.entries()) {
	const from = s.t;
	const to = (scenes[i + 1]?.t ?? stop) + 0.2;
	const inside = marks.filter((m) => m.t >= from && m.t < to);
	const caps = inside.filter((m) => m.kind === 'caption');
	const captions = caps.map((c, j) => ({
		text: c.text,
		a: c.t - from,
		b: Math.min((caps[j + 1]?.t ?? to - 0.6) - from, c.t - from + 7)
	}));
	const zooms = [];
	for (const z of inside.filter((m) => m.kind === 'zoom')) {
		const u = marks.find((m) => m.kind === 'unzoom' && m.t > z.t);
		zooms.push({ a: z.t - from, b: (u?.t ?? to) - from, rect: z.rect });
	}
	if (process.env.ONLY && process.env.ONLY !== String(i)) continue;
	segments.push(await card(`card${i}`, s.text, s.sub));
	segments.push(await sceneClip(`scene${i}`, from, to, captions, zooms));
	console.log(`scene ${i + 1}/${scenes.length}: ${s.text} (${(to - from).toFixed(1)} s)`);
}

if (mobile && mobileMarks?.length === 2) {
	const [a, b] = mobileMarks;
	const seconds = b.t - a.t;
	const file = `${WORK}mobile.mp4`;
	run([
		'-ss',
		a.t.toFixed(3),
		'-t',
		seconds.toFixed(3),
		'-i',
		mobile,
		'-loop',
		'1',
		'-t',
		seconds.toFixed(3),
		'-i',
		phoneStage,
		'-loop',
		'1',
		'-t',
		seconds.toFixed(3),
		'-i',
		phoneMask,
		'-filter_complex',
		`[0:v]fps=${FPS},setpts=PTS-STARTPTS,format=rgba[p];[2:v]format=gray[m];[p][m]alphamerge[s];` +
			`[1:v][s]overlay=${PHONE.x}:${PHONE.y},format=yuv420p[v]`,
		'-map',
		'[v]',
		...enc,
		file
	]);
	segments.push({ file, seconds });
}

segments.push(
	await card(
		'close',
		'TexInk',
		'Write. Compile. Share. Print. With an agent at your side.',
		168,
		5
	)
);
await browser.close();

// Cross-fade everything together.
const inputs = segments.flatMap((s) => ['-i', s.file]);
let graph = '';
let at = 0;
let prev = '0:v';
for (let i = 1; i < segments.length; i++) {
	at += segments[i - 1].seconds - FADE;
	const out = i === segments.length - 1 ? 'x' : `x${i}`;
	graph += `${graph ? ';' : ''}[${prev}][${i}:v]xfade=transition=fade:duration=${FADE}:offset=${at.toFixed(3)}[${out}]`;
	prev = out;
}
const total = at + segments.at(-1).seconds;
graph += `;[x]fade=t=in:st=0:d=0.8,fade=t=out:st=${(total - 1.2).toFixed(3)}:d=1.2,format=yuv420p[v]`;
writeFileSync(`${WORK}xfade.txt`, graph);
run([
	...inputs,
	'-filter_complex_script',
	`${WORK}xfade.txt`,
	'-map',
	'[v]',
	...enc,
	'-movflags',
	'+faststart',
	OUT
]);
console.log(`${OUT}: ${duration(OUT).toFixed(1)} s`);
