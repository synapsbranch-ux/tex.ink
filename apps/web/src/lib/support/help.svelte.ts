/** Opens the Help dialog from anywhere (header, account menu, editor). */
class Help {
	open = $state(false);
}

export const help = new Help();

/** Where the person is, so support sees what they saw. Nothing personal. */
export function helpContext(): Record<string, string> {
	const path = window.location.pathname;
	const project = /^\/project\/([0-9a-f-]{36})/.exec(path)?.[1];
	const ctx: Record<string, string> = {
		page: path,
		browser: browserName(navigator.userAgent),
		screen: `${window.innerWidth}×${window.innerHeight}`,
		language: navigator.language,
		timezone: Intl.DateTimeFormat().resolvedOptions().timeZone
	};
	if (project) ctx.project = project;
	return ctx;
}

/** "Firefox 133 on macOS": enough to reproduce, without the full string. */
export function browserName(ua: string): string {
	const browser =
		/Edg\/(\d+)/.exec(ua)?.[1] !== undefined
			? `Edge ${/Edg\/(\d+)/.exec(ua)?.[1]}`
			: /Firefox\/(\d+)/.exec(ua)
				? `Firefox ${/Firefox\/(\d+)/.exec(ua)?.[1]}`
				: /Chrome\/(\d+)/.exec(ua)
					? `Chrome ${/Chrome\/(\d+)/.exec(ua)?.[1]}`
					: /Version\/(\d+).*Safari/.exec(ua)
						? `Safari ${/Version\/(\d+)/.exec(ua)?.[1]}`
						: 'Another browser';
	const os = /Windows/.test(ua)
		? 'Windows'
		: /iPhone|iPad/.test(ua)
			? 'iOS'
			: /Mac OS X/.test(ua)
				? 'macOS'
				: /Android/.test(ua)
					? 'Android'
					: /Linux/.test(ua)
						? 'Linux'
						: 'another system';
	return `${browser} on ${os}`;
}
