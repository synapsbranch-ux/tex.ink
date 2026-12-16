// Recording helpers for the live demo (demo-live/README.md).
// Each scene is filmed as a sequence of sharp JPEG frames from Chromium's
// screencast (2x pixel density), with the times of camera moves, so the
// editor (build.mjs) can follow the action in a vertical frame.
import { createRequire } from 'node:module';
import { createHmac } from 'node:crypto';
import { existsSync as exists, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';

const require = createRequire(import.meta.url);
let pw;
try {
	pw = require('@playwright/test');
} catch {
	pw = require('playwright');
}
export const { chromium } = pw;

export const VIEW = { width: 1440, height: 900 };
export const SCALE = 2;
export const OUT = new URL('../demo-output/live/', import.meta.url).pathname;
export const APP = process.env.DEMO_APP_URL ?? 'https://app.tex.ink';

/** A pointer drawn into the page, since screen captures do not show one. */
export const POINTER = () => {
	const install = () => {
		if (document.getElementById('demo-pointer')) return;
		const dot = document.createElement('div');
		dot.id = 'demo-pointer';
		dot.innerHTML =
			'<svg width="26" height="26" viewBox="0 0 26 26"><path d="M5 3 L5 21 L10 16.5 L13.5 24 L16.5 22.7 L13 15.3 L19.5 15.3 Z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
		dot.style.cssText =
			'position:fixed;left:0;top:0;width:26px;height:26px;z-index:2147483647;pointer-events:none;' +
			'transform:translate(var(--px,-100px),var(--py,-100px));filter:drop-shadow(0 2px 3px rgba(0,0,0,.3))';
		const ring = document.createElement('div');
		ring.style.cssText =
			'position:fixed;left:0;top:0;width:34px;height:34px;margin:-17px 0 0 -17px;border-radius:50%;' +
			'background:rgba(67,70,185,.30);z-index:2147483646;pointer-events:none;opacity:0;transform:scale(.4)';
		document.documentElement.append(ring, dot);
		const last = sessionStorage.getItem('demo-pointer');
		if (last) {
			const [x, y] = JSON.parse(last);
			dot.style.transform = `translate(${x - 5}px,${y - 3}px)`;
		}
		addEventListener(
			'mousemove',
			(e) => {
				dot.style.transform = `translate(${e.clientX - 5}px,${e.clientY - 3}px)`;
				sessionStorage.setItem('demo-pointer', JSON.stringify([e.clientX, e.clientY]));
			},
			true
		);
		addEventListener(
			'mousedown',
			(e) => {
				ring.style.left = `${e.clientX}px`;
				ring.style.top = `${e.clientY}px`;
				ring.style.transition = 'none';
				ring.style.opacity = '1';
				ring.style.transform = 'scale(.4)';
				requestAnimationFrame(() => {
					ring.style.transition = 'opacity .45s, transform .45s';
					ring.style.opacity = '0';
					ring.style.transform = 'scale(1.3)';
				});
			},
			true
		);
	};
	if (document.readyState === 'loading') addEventListener('DOMContentLoaded', install);
	else install();
};

/**
 * Films one page. `start()` begins a take in OUT/<name>/, `stop()` writes
 * take.json: frames with their times, and the marks.
 */
export class Recorder {
	constructor(page) {
		this.page = page;
		this.mouse = { x: VIEW.width / 2, y: VIEW.height / 2 };
	}

	async start(name) {
		this.name = name;
		this.dir = `${OUT}${name}/`;
		rmSync(this.dir, { recursive: true, force: true });
		mkdirSync(`${this.dir}frames`, { recursive: true });
		this.frames = [];
		this.marks = [];
		this.t0 = Date.now() / 1000;
		this.cdp = await this.page.context().newCDPSession(this.page);
		this.cdp.on('Page.screencastFrame', async (f) => {
			const n = this.frames.length;
			const file = `frames/${String(n).padStart(6, '0')}.jpg`;
			writeFileSync(this.dir + file, Buffer.from(f.data, 'base64'));
			this.frames.push({ t: Date.now() / 1000 - this.t0, file });
			await this.cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
		});
		this.view = this.page.viewportSize() ?? VIEW;
		const dpr = await this.page.evaluate(() => devicePixelRatio);
		await this.cdp.send('Page.startScreencast', {
			format: 'jpeg',
			quality: 88,
			maxWidth: this.view.width * dpr,
			maxHeight: this.view.height * dpr,
			everyNthFrame: 1
		});
		// A first frame even when nothing moves.
		await this.page.evaluate(() => {
			const d = document.createElement('div');
			d.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1px;opacity:.01';
			document.body?.append(d);
			setTimeout(() => d.remove(), 100);
		});
		await this.wait(300);
	}

	now() {
		return Date.now() / 1000 - this.t0;
	}

	mark(kind, extra = {}) {
		this.marks.push({ t: this.now(), kind, ...extra });
	}

	/** The camera eases in on the element (or rectangle) until `wide()`. */
	async focus(target, pad = 24) {
		const r = typeof target.boundingBox === 'function' ? await target.boundingBox() : target;
		if (!r) return;
		this.mark('focus', {
			rect: { x: r.x - pad, y: r.y - pad, width: r.width + 2 * pad, height: r.height + 2 * pad }
		});
	}
	wide() {
		this.mark('wide');
	}
	/** Time between `fast()` and `normal()` plays sped up (waiting on the server). */
	fast(factor = 4) {
		this.mark('fast', { factor });
	}
	normal() {
		this.mark('normal');
	}

	async stop() {
		await this.wait(400);
		await this.cdp.send('Page.stopScreencast').catch(() => {});
		this.mark('end');
		writeFileSync(
			`${this.dir}take.json`,
			JSON.stringify(
				{ name: this.name, view: this.view, frames: this.frames, marks: this.marks },
				null,
				1
			)
		);
		await this.cdp.detach().catch(() => {});
	}

	wait(ms) {
		return new Promise((r) => setTimeout(r, ms));
	}

	/** Glides the pointer to the element, then clicks it. */
	async click(target, opts = {}) {
		await target.scrollIntoViewIfNeeded();
		await this.move(target, opts.at);
		await this.wait(160);
		const { x, y } = this.mouse;
		const box = await target.boundingBox();
		const position = { x: x - box.x, y: y - box.y };
		if (opts.double) await target.dblclick({ position });
		else await target.click({ position, modifiers: opts.modifiers });
	}

	async move(target, at) {
		const box = await target.boundingBox();
		if (!box) throw new Error('nothing to point at');
		const x = box.x + (at?.x ?? Math.min(box.width / 2, 60));
		const y = box.y + (at?.y ?? box.height / 2);
		const steps = Math.max(14, Math.round(Math.hypot(x - this.mouse.x, y - this.mouse.y) / 16));
		await this.page.mouse.move(x, y, { steps });
		this.mouse = { x, y };
	}

	type(text, delay = 45) {
		return this.page.keyboard.type(text, { delay });
	}
}

// ------------------------------------------------------------------ accounts

export const USERS_FILE = process.env.DEMO_USERS ?? '/mnt/project-files/deploy/demo-users.json';
export const users = () => JSON.parse(readFileSync(USERS_FILE, 'utf8'));

/** RFC 6238 code from a base32 secret. */
export function totp(secret, at = Date.now()) {
	const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
	let bits = '';
	for (const c of secret.replace(/=+$/, '').toUpperCase())
		bits += alphabet.indexOf(c).toString(2).padStart(5, '0');
	const key = Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
	const counter = Buffer.alloc(8);
	counter.writeBigUInt64BE(BigInt(Math.floor(at / 30000)));
	const h = createHmac('sha1', key).update(counter).digest();
	const o = h[h.length - 1] & 15;
	const n = (h.readUInt32BE(o) & 0x7fffffff) % 1e6;
	return String(n).padStart(6, '0');
}

const usedCode = {};

/** Signs the page in through auth.tex.ink (Zitadel login v2, password + TOTP). */
export async function login(page, email, { path = '/projects', heading = 'Projects' } = {}) {
	const u = users()[email];
	await page.goto(`${APP}${path}`);
	await page.getByRole('button', { name: 'Sign in', exact: true }).first().click();
	page.setDefaultTimeout(20000);
	const submit = page.getByTestId('submit-button');
	const name = page.getByLabel('Loginname');
	await page.waitForTimeout(800);
	for (let i = 0; i < 5 && (await name.inputValue()) !== u.login; i++) {
		await name.fill(u.login);
		await page.waitForTimeout(300);
	}
	await submit.click();
	const pw = page.locator('input[type=password]');
	await pw.waitFor({ timeout: 30000 });
	await page.waitForTimeout(800);
	for (let i = 0; i < 5 && (await pw.inputValue()) !== u.password; i++) {
		await pw.fill(u.password);
		await page.waitForTimeout(300);
	}
	await submit.click();
	for (let i = 0; i < 30 && !page.url().startsWith(APP); i++) {
		await page.waitForTimeout(1000);
		const code = page.locator('input[autocomplete=one-time-code], input[name=code]');
		if (!page.url().startsWith(APP) && (await code.count())) {
			let c = totp(u.totp_secret);
			while (usedCode[email] === c) {
				await page.waitForTimeout(2000);
				c = totp(u.totp_secret);
			}
			usedCode[email] = c;
			await page.waitForTimeout(500);
			await code.first().fill(c);
			await submit.click().catch(() => {});
			await page.waitForTimeout(2500);
		}
	}
	try {
		await page.getByRole('heading', { name: heading }).first().waitFor({ timeout: 30000 });
	} catch (e) {
		await page.screenshot({ path: '/tmp/login-fail.png' });
		console.log(
			'login stuck at',
			page.url(),
			(await page.locator('body').innerText()).slice(0, 300)
		);
		throw e;
	}
	page.setDefaultTimeout(30000);
}
