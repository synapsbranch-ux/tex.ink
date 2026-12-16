// Edits the live demo video from the takes record.mjs filmed:
//   node demo-live/build.mjs [--only id,id] [--out file.mp4] [--workers 3]
// Vertical 1080x1920 in the SynapsBranch "Legends of computing" style: pixel
// titles, captions lit word by word as the narrator speaks, the app in a
// rounded card whose camera follows the action, music under the voice.
// Narration: OpenRouter text-to-speech (ElevenLabs v3, voice "jessica"),
// cached in demo-output/live/voice/. Needs ffmpeg and OPENROUTER_API_KEY.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';

import { chromium, OUT } from './rec.mjs';
import { SCENES as ALL, SHORT_SCENES } from './script.mjs';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
	const i = args.indexOf(`--${name}`);
	return i >= 0 ? args[i + 1] : dflt;
};
const ONLY = opt('only', '')?.split(',').filter(Boolean) ?? [];
// --short: a vertical ad (~40 s), the app big and zoomed on the action.
const SHORT = args.includes('--short');
const SCENES = SHORT ? SHORT_SCENES : ALL;
const FILE = opt(
	'out',
	`${OUT}texink-demo${args.includes('--landscape') ? '-16x9' : SHORT ? '-short' : ''}.mp4`
);
const WORKERS = Number(opt('workers', '3'));
const MUSIC = opt('music', process.env.DEMO_MUSIC ?? '');
const FPS = 30;
// --landscape: 1920x1080 for YouTube, the caption beside the app.
const LAND = args.includes('--landscape');
const W = LAND ? 1920 : 1080;
const H = LAND ? 1080 : 1920;
const VOICE = { model: 'elevenlabs/eleven-v3', voice: 'jessica' };
const ASSETS = new URL('./assets/', import.meta.url).pathname;
const WORK = `${OUT}build${LAND ? '-16x9' : SHORT ? '-short' : ''}/`;
mkdirSync(WORK, { recursive: true });
mkdirSync(`${OUT}voice`, { recursive: true });

const run = (cmd, a) => execFileSync(cmd, a, { maxBuffer: 1 << 28 }).toString();
const duration = (f) =>
	Number(run('ffprobe', ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', f]));

// ---------------------------------------------------------------- narration
async function speak(text) {
	const key = createHash('sha1')
		.update(JSON.stringify([VOICE, text]))
		.digest('hex')
		.slice(0, 16);
	const file = `${OUT}voice/${key}.mp3`;
	if (!existsSync(file)) {
		for (let attempt = 1; ; attempt++) {
			const res = await fetch('https://openrouter.ai/api/v1/audio/speech', {
				method: 'POST',
				headers: {
					authorization: `Bearer ${process.env.OPENROUTER_API_KEY}`,
					'content-type': 'application/json'
				},
				body: JSON.stringify({ ...VOICE, input: text, response_format: 'mp3' })
			});
			if (res.ok) {
				writeFileSync(file, Buffer.from(await res.arrayBuffer()));
				break;
			}
			if (attempt >= 4) throw new Error(`speech: ${res.status} ${await res.text()}`);
			await new Promise((r) => setTimeout(r, 2000 * attempt));
		}
	}
	// Where the voice starts and stops inside the file.
	const total = duration(file);
	const log = spawnSync('ffmpeg', [
		'-hide_banner',
		'-i',
		file,
		'-af',
		'silencedetect=n=-40dB:d=0.12',
		'-f',
		'null',
		'-'
	]).stderr;
	let a = 0;
	let b = total;
	const text2 = log.toString();
	const ends = [...text2.matchAll(/silence_end: ([\d.]+)/g)].map((m) => Number(m[1]));
	const starts = [...text2.matchAll(/silence_start: ([\d.]+)/g)].map((m) => Number(m[1]));
	if (starts[0] !== undefined && starts[0] < 0.05 && ends[0] !== undefined) a = ends[0];
	const lastStart = starts.at(-1);
	if (lastStart !== undefined && lastStart > total - 1.2 && ends.length < starts.length)
		b = lastStart;
	return { file, total, a, b };
}

/** Word timings, spread over the spoken span by length, with pauses at punctuation. */
function words(text, a, b) {
	const list = text.split(/\s+/).filter(Boolean);
	const weight = (w) =>
		w.replace(/[^\p{L}\p{N}]/gu, '').length +
		2 +
		(/[,;:]$/.test(w) ? 3 : 0) +
		(/[.!?]$/.test(w) ? 5 : 0);
	const total = list.reduce((s, w) => s + weight(w), 0);
	let t = a;
	return list.map((w) => {
		const d = ((b - a) * weight(w)) / total;
		const item = { w, a: t, b: t + d };
		t += d;
		return item;
	});
}

// ------------------------------------------------------------------ timeline
const GAP = 0.4; // between narration lines
const LEAD = 0.5; // before the first line of a scene
const TAIL = 0.7; // after the last line
const XFADE = 0.45;

function warp(take, target, window = null) {
	// Output time -> recording time. Segments between fast() and normal() play faster.
	const end =
		window?.[1] ?? take.marks.find((m) => m.kind === 'end')?.t ?? take.frames.at(-1)?.t ?? 1;
	const begin = window?.[0] ?? take.marks.find((m) => m.kind === 'begin')?.t ?? 0;
	const segs = [];
	let t = begin;
	let f = 1;
	for (const m of take.marks.filter((m) => m.kind === 'fast' || m.kind === 'normal')) {
		if (m.t <= t) {
			f = m.kind === 'fast' ? m.factor : 1;
			continue;
		}
		segs.push({ a: t, b: Math.min(m.t, end), f });
		t = Math.min(m.t, end);
		f = m.kind === 'fast' ? m.factor : 1;
	}
	if (t < end) segs.push({ a: t, b: end, f });
	const natural = segs.reduce((s, g) => s + (g.b - g.a) / g.f, 0);
	let speed = natural / target;
	speed = Math.min(SHORT ? 3.5 : 2.2, Math.max(0.9, speed));
	const length = Math.max(target, natural / speed);
	return {
		length,
		at(tau) {
			let left = tau * speed;
			for (const g of segs) {
				const d = (g.b - g.a) / g.f;
				if (left <= d) return g.a + left * g.f;
				left -= d;
			}
			return end;
		},
		inverse(rt) {
			let out = 0;
			for (const g of segs) {
				if (rt <= g.a) break;
				out += (Math.min(rt, g.b) - g.a) / g.f;
			}
			return out / speed;
		}
	};
}

const scenes = SCENES.filter((s) => !ONLY.length || ONLY.includes(s.id));
const timeline = [];
let clock = 0;
for (const [i, s] of scenes.entries()) {
	const lines = [];
	let t = LEAD;
	for (const text of s.lines) {
		const v = await speak(text);
		lines.push({ text, file: v.file, start: t, words: words(text, t + v.a, t + v.b) });
		t += v.total + GAP;
	}
	const spoken = t - GAP + TAIL;
	let take = null;
	let length = Math.max(spoken, s.min ?? 3);
	if (s.take) {
		const path = `${OUT}${s.take}/take.json`;
		if (!existsSync(path)) throw new Error(`no take for ${s.id}: record it first`);
		take = JSON.parse(readFileSync(path, 'utf8'));
		take.dir = `${OUT}${s.take}/`;
		take.warp = warp(take, length, s.window);
		length = take.warp.length;
		if (s.cams || SHORT) {
			// Scripted camera moves, then the take's close-ups after them, starting close.
			const last = s.cams?.at(-1)?.t ?? -1;
			const cams = [
				...(s.cams ?? []),
				...take.marks.filter((m) => m.kind === 'focus' && m.t > last)
			];
			take.focus = cams.map((m) => ({
				t: Math.max(0, take.warp.inverse(m.t)),
				rect: m.rect
			}));
			if (take.focus[0]) take.focus[0].t = -10;
		} else if (s.camera === 'free') {
			take.focus = take.marks
				.filter((m) => m.kind === 'focus' || m.kind === 'wide')
				.map((m) => ({ t: take.warp.inverse(m.t), rect: m.rect ?? null }));
		} else {
			// Tight camera: open on the first close-up unless it comes late, and once
			// close, stay close (a pull-back holds the last close-up instead).
			const marks = take.marks.filter((m) => m.kind === 'focus' || m.kind === 'wide');
			const first = marks.findIndex((m) => m.kind === 'focus');
			take.focus = marks
				.filter((m, j) => m.kind === 'focus' || j < first)
				.map((m) => ({ t: take.warp.inverse(m.t), rect: m.rect ?? null }));
			if (first >= 0 && marks[first].t - (s.window?.[0] ?? 0) < 3.5)
				take.focus = take.focus.filter((m) => m.rect).map((m, j) => (j ? m : { ...m, t: -10 }));
		}
	}
	timeline.push({ ...s, index: i, start: clock, length, lines, take });
	clock += length;
}
const TOTAL = clock;
console.log(`timeline: ${scenes.length} scenes, ${TOTAL.toFixed(1)} s`);
writeFileSync(
	`${WORK}timeline.json`,
	JSON.stringify(
		timeline.map((s) => ({ id: s.id, start: s.start, length: s.length })),
		null,
		1
	)
);

// ------------------------------------------------------------------ camera
const CARD_W = LAND ? 1180 : 1000;
const CARD_MIN_H = SHORT ? 1200 : LAND ? 560 : 600;
const CARD_MAX_H = LAND ? 700 : SHORT ? 1200 : 1000;
// Crop widths in page pixels: the short never shows more than MAX_CROP (zoom >= 1.15).
const MIN_CROP = SHORT ? 520 : 380;
const MAX_CROP = SHORT ? 870 : LAND ? 940 : 780;
const ease = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));
const lerp = (a, b, k) => a + (b - a) * k;
const lerpRect = (r, s, k) => ({
	x: lerp(r.x, s.x, k),
	y: lerp(r.y, s.y, k),
	width: lerp(r.width, s.width, k),
	height: lerp(r.height, s.height, k)
});

/** The crop for a focus rectangle: the card's shape, around the element, inside the page. */
function frameFor(rect, FULL) {
	if (!rect) return FULL;
	let { x, y, width, height } = rect;
	width = Math.max(width, MIN_CROP);
	height = Math.max(height, 240);
	let cx = x + width / 2;
	const cy = y + height / 2;
	// Card height follows the shape, within limits.
	let aspect = width / height;
	const minA = CARD_W / CARD_MAX_H;
	const maxA = CARD_W / CARD_MIN_H;
	aspect = Math.min(maxA, Math.max(minA, aspect));
	if (width / height < aspect) width = height * aspect;
	else height = width / aspect;
	if (width > MAX_CROP) {
		// Too wide to read: keep its left part, where text starts.
		width = MAX_CROP;
		height = width / aspect;
		cx = Math.min(cx, rect.x - 20 + width / 2);
	}
	if (width > FULL.width) {
		width = FULL.width;
		height = width / aspect;
	}
	if (height > FULL.height) {
		height = FULL.height;
		width = height * aspect;
	}
	x = Math.min(Math.max(cx - width / 2, 0), FULL.width - width);
	y = Math.min(Math.max(cy - height / 2, 0), FULL.height - height);
	return { x, y, width, height };
}

function camera(scene, t) {
	const moves = scene.take?.focus ?? [];
	const FULL = { x: 0, y: 0, ...scene.take.view };
	let from = FULL;
	let current = FULL;
	let since = -10;
	for (const m of moves) {
		if (m.t > t) break;
		from = lerpRect(from, current, ease((m.t - since) / 0.8));
		current = frameFor(m.rect, FULL);
		since = m.t;
	}
	return lerpRect(from, current, ease((t - since) / 0.8));
}

function frameAt(take, rt) {
	const f = take.frames;
	let lo = 0;
	let hi = f.length - 1;
	if (rt <= f[0].t) return f[0].file;
	while (lo < hi) {
		const mid = (lo + hi + 1) >> 1;
		if (f[mid].t <= rt) lo = mid;
		else hi = mid - 1;
	}
	return f[lo].file;
}

/** Everything the page needs to draw frame n. */
function state(n) {
	const t = n / FPS;
	let i = timeline.findIndex((s) => t >= s.start && t < s.start + s.length);
	if (i < 0) i = timeline.length - 1;
	const s = timeline[i];
	const local = t - s.start;
	const shot = (scene, lt) => {
		if (!scene?.take) return null;
		const crop = camera(scene, lt);
		return {
			src: `file://${scene.take.dir}${frameAt(scene.take, scene.take.warp.at(lt))}`,
			crop,
			view: scene.take.view
		};
	};
	const prev = timeline[i - 1];
	const fade = prev && local < XFADE ? local / XFADE : 1;
	let line = null;
	for (const l of s.lines) if (local >= l.start - 0.15) line = l;
	const caption = line
		? {
				words: line.words.map((w) => ({ w: w.w, s: local >= w.b ? 2 : local >= w.a ? 1 : 0 }))
			}
		: null;
	return {
		t,
		scene: i,
		kind: s.kind ?? 'app',
		title: s.title,
		label: s.label ?? '',
		step: s.step ?? null,
		local,
		fade,
		shot: shot(s, local),
		prevShot: fade < 1 ? shot(prev, prev.length - 0.001) : null,
		caption
	};
}

// ------------------------------------------------------------------ drawing
const font = (file) => `data:font/woff2;base64,${readFileSync(ASSETS + file).toString('base64')}`;
const logo = `data:image/svg+xml;base64,${readFileSync(new URL('../../../packages/ui/brand/logo.svg', import.meta.url)).toString('base64')}`;
const logoWhite = `data:image/svg+xml;base64,${readFileSync(new URL('../../../packages/ui/brand/logo-white.svg', import.meta.url)).toString('base64')}`;
const STEPS = timeline.filter((s) => s.step).length;

const PAGE = `<!doctype html><html><head><style>
@font-face{font-family:Pixel;src:url(${font('jersey10.woff2')})}
@font-face{font-family:Jakarta;src:url(${font('plus-jakarta-sans.woff2')});font-weight:200 800}
@font-face{font-family:Mono;src:url(${font('space-mono.woff2')})}
:root{--ink:#2A1BAB;--mid:#4346B9;--soft:#8AB8E6;--bg:#F5F5F5}
*{box-sizing:border-box}
body{margin:0;width:${W}px;height:${H}px;overflow:hidden;background:var(--bg);color:var(--ink);-webkit-font-smoothing:antialiased}
.mono{font-family:Mono;text-transform:uppercase;letter-spacing:.16em;font-size:22px;color:var(--mid)}
#head{position:absolute;left:80px;right:80px;top:110px;height:58px;display:flex;align-items:center;justify-content:space-between}
#head .brand{display:flex;align-items:center;gap:20px}
#head img{width:58px;height:58px}
#title{position:absolute;left:76px;right:60px;top:196px;font-family:Pixel;font-size:120px;line-height:.92;letter-spacing:.02em;text-transform:uppercase;transform-origin:left top;transform:scaleX(1.18)}
#caption{position:absolute;left:80px;right:80px;top:410px;font-family:Jakarta;font-weight:600;font-size:50px;line-height:1.18;letter-spacing:-.02em}
#caption span{color:var(--soft);transition:none}
#caption span.on{color:var(--ink);background:linear-gradient(to top,var(--soft) 0,var(--soft) 26%,transparent 26%)}
#caption span.done{color:var(--ink)}
#stage{position:absolute;left:40px;top:630px;width:${CARD_W}px;height:${CARD_MAX_H}px}
.card{position:absolute;left:0;width:${CARD_W}px;border:5px solid var(--ink);border-radius:24px;overflow:hidden;background:#fff}
.card img{position:absolute;left:0;top:0;transform-origin:0 0;width:1440px;height:900px}
#below{position:absolute;left:80px;right:80px;top:1680px;display:flex;justify-content:space-between;align-items:flex-start}
#step{font-family:Pixel;font-size:120px;line-height:.8;transform-origin:left top;transform:scaleX(1.18)}
#bars{display:flex;gap:6px;margin-top:18px}
#bars i{display:block;width:16px;height:16px;border-radius:4px;background:var(--soft)}
#bars i.done{background:var(--ink)}
#right{text-align:right;line-height:1.7;white-space:nowrap;font-size:20px}
#foot{position:absolute;left:80px;right:80px;bottom:56px;display:none;justify-content:space-between;font-size:19px;line-height:1.45}
#foot div:last-child{text-align:right}
.live::before{content:'';display:inline-block;width:14px;height:14px;border-radius:50%;background:#e5484d;margin-right:12px;vertical-align:1px}
#hero{position:absolute;inset:0;display:none}
#hero.show{display:block}
#hero .big{position:absolute;left:76px;top:820px;font-family:Pixel;font-size:300px;line-height:.8;transform-origin:left top;transform:scaleX(1.18)}
#end{position:absolute;inset:0;background:#4F55C8;display:none;color:#fff;text-align:center}
#end.show{display:block}
#end img{position:absolute;left:50%;top:700px;width:220px;height:220px;margin-left:-110px}
#end .name{position:absolute;left:0;right:0;top:980px;font-family:Pixel;font-size:120px;letter-spacing:.04em}
#end .tag{position:absolute;left:0;right:0;top:1140px;font-family:Jakarta;font-weight:500;font-size:40px;line-height:1.4;color:#fff}
#end .url{position:absolute;left:0;right:0;top:1300px;font-family:Mono;font-size:30px;letter-spacing:.2em;color:#dfe6ff}
${
	LAND
		? `
#head{top:56px}
#title{top:132px;font-size:112px}
#caption{left:80px;right:auto;width:560px;top:330px;font-size:44px}
#stage{left:700px;top:260px}
#below{left:80px;right:auto;width:600px;top:640px;flex-direction:column;gap:18px}
#right{text-align:left}
#foot{display:flex;bottom:34px;font-size:16px;right:auto;width:560px;flex-direction:column;gap:10px}
#foot div:last-child{text-align:left}
#hero .big{left:700px;top:520px;font-size:240px}
#end img{top:250px;width:200px;height:200px;margin-left:-100px}
#end .name{top:490px}
#end .tag{top:640px}
#end .url{top:790px}
`
		: ''
}${
	SHORT
		? `
#head{top:64px;left:48px;right:48px}
#title{left:46px;top:150px;font-size:104px}
#stage{left:40px;top:290px}
.card{border-width:4px;border-radius:28px;box-shadow:0 18px 50px rgba(42,27,171,.16)}
#caption{left:56px;right:56px;top:1530px;font-size:60px;line-height:1.16}
#below,#foot{display:none}
#cta{position:absolute;left:0;right:0;bottom:84px;text-align:center;font-size:30px;color:var(--ink)}
#hero .big{left:46px;top:760px}
`
		: '#cta{display:none}'
}
</style></head><body>
<div id="main">
<div id="head"><div class="brand"><img src="${logo}"><span class="mono" style="color:var(--ink);font-size:24px">SynapsBranch</span></div><span class="mono" style="color:var(--ink);font-size:24px">${SHORT ? 'TexInk' : 'TexInk · A to Z'}</span></div>
<div id="title"></div>
<div id="caption"></div>
<div id="stage"><div class="card" id="cardB"><img id="imgB"></div><div class="card" id="cardA"><img id="imgA"></div></div>
<div id="hero"><div class="big"></div></div>
<div id="below"><div><div id="step"></div><div id="bars">${'<i></i>'.repeat(STEPS)}</div></div><div id="right" class="mono"><div class="live">Live · app.tex.ink</div><div id="label"></div></div></div>
<div id="cta" class="mono">Start free · tex.ink</div>
<div id="foot" class="mono"><div>Real screen recordings<br>demo accounts · Dec 2026</div><div>Music: SynapsBranch library<br>Voice: ElevenLabs via OpenRouter</div></div>
</div>
<div id="end"><img src="${logoWhite}"><div class="name">TEXINK</div><div class="tag">LaTeX, written together.<br>Start free, nothing to install.</div><div class="url">TEX.INK</div></div>
<script>
const $=(id)=>document.getElementById(id);
let last={};
function place(card,img,shot,alpha){
  if(!shot){card.style.display='none';return Promise.resolve();}
  card.style.display='block';
  const c=shot.crop; let k=${CARD_W}/c.width; if(c.height*k>${CARD_MAX_H}) k=${CARD_MAX_H}/c.height;
  const w=Math.round(c.width*k), h=Math.round(c.height*k);
  card.style.width=w+'px'; card.style.height=h+'px';
  card.style.left=Math.round((${CARD_W}-w)/2)+'px'; card.style.top=Math.round((${CARD_MAX_H}-h)/2)+'px';
  img.style.width=shot.view.width+'px'; img.style.height=shot.view.height+'px';
  card.style.opacity=alpha;
  img.style.transform='scale('+k+') translate('+(-c.x)+'px,'+(-c.y)+'px)';
  if(img.dataset.src!==shot.src){img.dataset.src=shot.src;img.src=shot.src;return img.decode().catch(()=>{});}
  return Promise.resolve();
}
window.draw=async(s)=>{
  const end=s.kind==='end';
  $('end').classList.toggle('show',end); $('main').style.display=end?'none':'block';
  if(end){ $('end').style.opacity=Math.min(1,s.local/0.5); return; }
  if(last.title!==s.title){$('title').textContent=s.title;last.title=s.title;}
  const k=Math.min(1,s.local/0.35); $('title').style.opacity=s.fade<1?k:1;
  const cap=s.caption?s.caption.words.map(w=>'<span class="'+(w.s===2?'done':w.s===1?'on':'')+'">'+w.w.replace(/&/g,'&amp;').replace(/</g,'&lt;')+'</span>').join(' '):'';
  if(last.cap!==cap){$('caption').innerHTML=cap;last.cap=cap;}
  $('hero').classList.toggle('show',s.kind==='hero');
  if(s.kind==='hero') $('hero').querySelector('.big').textContent=s.label.toUpperCase();
  $('step').textContent=s.step?String(s.step).padStart(2,'0'):'';
  $('bars').style.visibility=s.step?'visible':'hidden';
  [...$('bars').children].forEach((b,i)=>b.className=s.step&&i<s.step?'done':'');
  $('label').textContent=s.kind==='hero'?'':s.label;
  $('below').style.visibility=s.kind==='hero'?'hidden':'visible';
  await Promise.all([place($('cardA'),$('imgA'),s.shot,s.prevShot?s.fade:1),place($('cardB'),$('imgB'),s.prevShot,1)]);
};
</script></body></html>`;
writeFileSync(`${WORK}page.html`, PAGE);

async function renderPart(part, from, to) {
	const file = `${WORK}part${part}.mp4`;
	const browser = await chromium.launch({ args: ['--allow-file-access-from-files'] });
	const page = await browser.newPage({ viewport: { width: W, height: H } });
	await page.goto(`file://${WORK}page.html`);
	await page.evaluate(() => document.fonts.ready);
	const ff = spawn(
		'ffmpeg',
		[
			'-y',
			'-loglevel',
			'error',
			'-f',
			'image2pipe',
			'-framerate',
			String(FPS),
			'-c:v',
			'mjpeg',
			'-i',
			'-',
			'-c:v',
			'libx264',
			'-preset',
			'medium',
			'-crf',
			'18',
			'-pix_fmt',
			'yuv420p',
			'-r',
			String(FPS),
			file
		],
		{ stdio: ['pipe', 'inherit', 'inherit'] }
	);
	for (let n = from; n < to; n++) {
		await page.evaluate((s) => window.draw(s), state(n));
		const jpg = await page.screenshot({ type: 'jpeg', quality: 94 });
		if (!ff.stdin.write(jpg)) await new Promise((r) => ff.stdin.once('drain', r));
		if ((n - from) % 300 === 0) console.log(`part ${part}: ${n - from}/${to - from}`);
	}
	ff.stdin.end();
	await new Promise((r) => ff.on('close', r));
	await browser.close();
	return file;
}

const frames = Math.round(TOTAL * FPS);
const per = Math.ceil(frames / WORKERS);
const parts = await Promise.all(
	Array.from({ length: WORKERS }, (_, k) => renderPart(k, k * per, Math.min(frames, (k + 1) * per)))
);
writeFileSync(`${WORK}parts.txt`, parts.map((p) => `file '${p}'`).join('\n'));
run('ffmpeg', [
	'-y',
	'-loglevel',
	'error',
	'-f',
	'concat',
	'-safe',
	'0',
	'-i',
	`${WORK}parts.txt`,
	'-c',
	'copy',
	`${WORK}video.mp4`
]);

// ------------------------------------------------------------------ sound
const voiceInputs = [];
const delays = [];
let k = 0;
for (const s of timeline)
	for (const l of s.lines) {
		voiceInputs.push('-i', l.file);
		const ms = Math.round((s.start + l.start) * 1000);
		delays.push(`[${k}:a]aresample=48000,aformat=channel_layouts=stereo,adelay=${ms}|${ms}[v${k}]`);
		k++;
	}
const mix = `${delays.join(';')};${Array.from({ length: k }, (_, j) => `[v${j}]`).join('')}amix=inputs=${k}:normalize=0:dropout_transition=0,apad,atrim=0:${TOTAL.toFixed(3)}[voice]`;
run('ffmpeg', [
	'-y',
	'-loglevel',
	'error',
	...voiceInputs,
	'-filter_complex',
	mix,
	'-map',
	'[voice]',
	'-c:a',
	'pcm_s16le',
	`${WORK}voice.wav`
]);
let audio = `${WORK}voice.wav`;
if (MUSIC) {
	const fadeOut = Math.max(0, TOTAL - 3.5).toFixed(2);
	run('ffmpeg', [
		'-y',
		'-loglevel',
		'error',
		'-i',
		`${WORK}voice.wav`,
		'-stream_loop',
		'-1',
		'-i',
		MUSIC,
		'-filter_complex',
		`[1:a]aresample=48000,atrim=0:${TOTAL.toFixed(3)},volume=0.30,afade=t=in:d=1.5,afade=t=out:st=${fadeOut}:d=3.5[m];` +
			`[0:a]asplit=2[v1][v2];[m][v2]sidechaincompress=threshold=0.03:ratio=6:attack=40:release=600[md];` +
			`[v1][md]amix=inputs=2:normalize=0,alimiter=limit=0.95[a]`,
		'-map',
		'[a]',
		'-c:a',
		'pcm_s16le',
		`${WORK}mix.wav`
	]);
	audio = `${WORK}mix.wav`;
}
run('ffmpeg', [
	'-y',
	'-loglevel',
	'error',
	'-i',
	`${WORK}video.mp4`,
	'-i',
	audio,
	'-map',
	'0:v',
	'-map',
	'1:a',
	'-c:v',
	'copy',
	'-c:a',
	'aac',
	'-b:a',
	'192k',
	'-shortest',
	'-movflags',
	'+faststart',
	FILE
]);
console.log(`wrote ${FILE} (${TOTAL.toFixed(1)} s)`);
