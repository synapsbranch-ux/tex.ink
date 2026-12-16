// The live demo, scene by scene: the take filmed by record.mjs, the pixel
// title, the label under the card, and the narration (one caption per line).
let step = 0;
const app = (id, title, label, lines, take = id) => ({
	id,
	take,
	title,
	label,
	step: ++step,
	lines
});

export const SCENES = [
	{
		id: 'intro',
		kind: 'hero',
		title: 'TexInk',
		label: 'A to Z',
		lines: [
			'This is TexInk.',
			'LaTeX, written together, with an assistant that writes alongside you.',
			'Here is the whole app, from A to Z, recorded live.'
		]
	},
	app('landing', 'The website', 'tex.ink', [
		'It all starts at tex dot ink.',
		'No installation, no credit card. Just your browser.'
	]),
	app('signin', 'Sign in', 'auth.tex.ink', [
		'Sign in with your account, protected by two-step verification.'
	]),
	app('dashboard', 'Projects', 'Dashboard and templates', [
		'Your projects live on one dashboard.',
		'Start blank, or from a template: theses, papers, CVs, slides and letters.',
		"Let's start a new paper on wind power forecasting."
	]),
	app('writing', 'Writing', 'Smart completion', [
		'Write LaTeX, with help.',
		'Commands, environments and packages complete as you type,',
		'and formatting is one click away.'
	]),
	app('packages', 'Packages', 'All of TeX Live', [
		'Every TeX Live package is available.',
		'Describe what you need in plain words, and add the package in one click.'
	]),
	app('compile', 'Compile', 'Sandboxed builds', [
		'Compile, and the PDF appears in seconds. Each build runs in its own sandbox.',
		'Control-click a line to find it in the PDF.'
	]),
	app('errors', 'Errors', 'Explain and fix', [
		'Made a mistake? The log points straight to it.',
		'Ask the AI to explain the error in plain language,',
		'or let it fix the line for you, and compile again.'
	]),
	app('agent', 'The agent', 'AI assistant', [
		'Now, the assistant.',
		'Ask for a whole introduction.',
		'The agent reads your files, and writes in place while you watch,',
		'then compiles to check its work.',
		'Every step is listed, and every turn can be undone in one click.'
	]),
	app('rephrase', 'Rephrase', 'AI on a selection', [
		'Select a sentence to rephrase, shorten or translate it.',
		'Nothing changes until you accept.'
	]),
	app('figure', 'Figures', 'TikZ from a sentence', [
		'Describe a chart, and TexInk draws it in TikZ, previewed in the sandbox.',
		'Ask for changes in plain words, then insert it.'
	]),
	app('image', 'Images', 'Generated pictures', [
		'It can generate pictures too,',
		'and they land in your project, ready to compile.'
	]),
	app('spellcheck', 'Spelling', 'Checked as you type', [
		'Spelling is checked as you type, in your prose only.',
		'Right-click a word to fix it.'
	]),
	app('share', 'Sharing', 'People and links', [
		"Now let's bring in a co-author.",
		'Invite people by email with the role you choose, or turn on a read-only link.'
	]),
	app('collab-alan', 'Invitations', "Alan's dashboard", [
		'Alan finds the invitation on his dashboard, and joins in one click.'
	]),
	app('collab', 'Together', 'Real-time editing', [
		'Now you write together, live. His cursor and his words appear as he types.'
	]),
	app('comments', 'Comments', 'Mentions and replies', [
		'Select text to leave a comment, and mention someone to notify them.',
		'Replies arrive right away.'
	]),
	app('suggest', 'Suggestions', 'Track changes', [
		'Prefer to review? In suggesting mode, edits arrive as tracked changes.',
		'Accept or reject each one.'
	]),
	app('chat', 'Chat', 'Project chat', ['Every project has its own chat, with mentions too.']),
	app('history', 'History', 'Every version kept', [
		'Every version is kept.',
		'Label a version, compare it with now, and restore a file if you need to.'
	]),
	app('mcp', 'Your AI tools', 'MCP and tokens', [
		'Use Claude, or any MCP client, with a personal token.',
		'Its edits arrive as suggestions for you to review.'
	]),
	app('models', 'Your models', 'Models and your own key', [
		'Pick the model for each job, or bring your own OpenRouter key.'
	]),
	app('teams', 'Teams', 'Workspaces for a lab', [
		'Teams share projects, templates, and one plan for the whole lab.'
	]),
	app('plans', 'Plans', 'Free, Pro and more', [
		'Start free, and upgrade monthly or yearly when you need more.'
	]),
	app('notifications', 'Notifications', 'Never miss a reply', [
		'Notifications keep you up to date, in the app and by email.'
	]),
	app('publicpage', 'Public page', 'Read-only link', [
		'A public link lets anyone read the source and the PDF.'
	]),
	app('phone', 'On your phone', 'Responsive', ['And it all works on your phone, too.']),
	app('dark', 'Dark mode', 'Preferences', ['Light or dark, as you like.']),
	app('admin', 'Admin', 'Admin console', [
		'Behind the scenes, an admin console',
		'shows users, compile workers, AI usage, plans and the audit trail.'
	]),
	{
		id: 'outro',
		kind: 'hero',
		title: 'TexInk',
		label: 'tex.ink',
		lines: ['TexInk. LaTeX, written together.', 'Start free, at tex dot ink.']
	},
	{ id: 'end', kind: 'end', title: '', lines: [], min: 3.5 }
];
